//! Display power (`docs/MOSAIC-DISPLAY-PLAN.md` §2 "Power", owner decision 7): `POST power`
//! switches a screen's display off and on with DPMS through the display source
//! ([`DisplaySource::set_power`]: the KMS connector's `DPMS` property on Linux) and, where a
//! screen has it switched on, with HDMI-CEC (IDN's `idn-cec` library on the Linux kernel's
//! `/dev/cecN`: *Standby* and *Image View On* to the TV, and *Give Device Power Status* to
//! read whether it is on).
//!
//! CEC is off by default per screen (`cec` in `POST power`). Which CEC device reaches which
//! screen: the one an admin chose for it (`cecDevice`: a USB adapter, or a connector its adapter
//! doesn't name), else an adapter that names its DRM connector (the kernel's connector info, a
//! GPU with CEC on its HDMI) goes with that screen; adapters that don't (a USB-CEC adapter) go
//! to the connected screens left, one each, by number. Every screen is on when the box starts.
//!
//! `POST tv` asks a screen's TV by itself, as IDN's display service's `tv` command does
//! (`docs/MEDIA-API.md` §9): on (*Image View On*), standby (*Standby*), or on and to this box's
//! input (*Image View On*, then *Active Source* with the adapter's physical address). Each TV
//! that CEC is used for is asked its power now and then ([`TV_ASK_EVERY`], and right after a
//! command); a change and each ask are kept with their time (IDN's `tv` and `tv_asked`
//! events) and logged. Not tried on a real TV yet: nothing here has one.
//!
//! The same `POST tv` presses the TV's volume and mute keys (IDN Beta69's `tv {volume?, steps?,
//! mute?}`): *User Control Pressed* Volume Up, Volume Down or Mute, then *User Control
//! Released*, to the TV (one that plays through a sound bar or receiver passes them on). Where
//! it is said (*Give Audio Status*, to the sound system first, its follower in HDMI-CEC, else
//! to the TV: many TVs don't say, or only while their own speakers play), the volume and mute
//! are asked with the TV's power while it is on, and kept the same way; a TV whose sound isn't
//! said is asked again only now and then ([`AUDIO_ASK_QUIET`], and once after a key press).
//! Mute true or false where the sound isn't said: the remote's *Mute Function* or *Restore
//! Volume Function*, which set it either way. HDMI-CEC has no volume set to a number.

use crate::screens::Screens;
use displays::DisplaySource;
use protocol::mosaic::{
    MosaicPowerState, MosaicTv, MosaicTvAsk, MosaicTvMute, MosaicTvPower, MosaicTvVolume,
};
use protocol::mosaic_box::{BoxPower, BoxScreenPower, BoxState, BoxTv};
use protocol::{ApiError, ErrorCode};
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// A CEC adapter of the box.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CecAdapter {
    /// Its device (`/dev/cec0`).
    pub path: String,
    /// The DRM card number and connector id it is wired to, when it says (absent: a USB
    /// adapter, or a kernel before connector info).
    pub connector: Option<(u32, u32)>,
}

/// A TV's sound as it says it (*Report Audio Status*).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TvAudio {
    /// 0–100 (`None`: it says it doesn't know).
    pub volume: Option<u8>,
    pub muted: bool,
}

/// The box's HDMI-CEC adapters.
pub trait Cec: Send + Sync + 'static {
    /// The adapters now.
    fn adapters(&self) -> Vec<CecAdapter>;
    /// *Image View On* to the TV: it comes out of standby and shows this input.
    fn wake(&self, path: &str) -> anyhow::Result<()>;
    /// *Standby* to the TV.
    fn standby(&self, path: &str) -> anyhow::Result<()>;
    /// *Image View On*, then *Active Source* with the adapter's physical address: the TV
    /// comes out of standby and switches to this box's input.
    fn input(&self, path: &str) -> anyhow::Result<()>;
    /// *Give Device Power Status* to the TV (blocks up to about a second).
    fn power_status(&self, path: &str) -> anyhow::Result<MosaicTvPower>;
    /// The remote's volume key to the TV `steps` times (*User Control Pressed* Volume Up or
    /// Volume Down, then *User Control Released*, each time).
    fn volume(&self, path: &str, up: bool, steps: u8) -> anyhow::Result<()>;
    /// The remote's mute key to the TV (it mutes or unmutes: the other of what it is).
    fn mute_key(&self, path: &str) -> anyhow::Result<()>;
    /// The remote's *Mute Function* (`muted`) or *Restore Volume Function* key to the TV: it
    /// mutes, or unmutes, whatever it is now (where the TV knows these keys).
    fn mute_set(&self, path: &str, muted: bool) -> anyhow::Result<()>;
    /// *Give Audio Status* (blocks up to about a second per device asked): the volume and
    /// mute, from the sound system (a sound bar or receiver) or else the TV
    /// ([`audio_from_either`]). `Err`: neither said it (many TVs don't).
    fn audio_status(&self, path: &str) -> anyhow::Result<TvAudio>;
}

/// HDMI-CEC's logical address of the TV.
pub const CEC_TV: u8 = 0;
/// HDMI-CEC's logical address of the Audio System (a sound bar or receiver): the follower of
/// *Give Audio Status*.
pub const CEC_AUDIO_SYSTEM: u8 = 5;

/// *Give Audio Status* to whoever says a TV's sound: the one that said it last (`known`)
/// first, else the Audio System (the message's follower in HDMI-CEC), then the other (some TVs
/// say it themselves); `ask` asks one logical address. The answer, and who gave it (`None`:
/// neither, so the next ask starts with the Audio System again).
pub fn audio_from_either(
    known: Option<u8>,
    mut ask: impl FnMut(u8) -> anyhow::Result<TvAudio>,
) -> (anyhow::Result<TvAudio>, Option<u8>) {
    let first = if known == Some(CEC_TV) {
        CEC_TV
    } else {
        CEC_AUDIO_SYSTEM
    };
    let second = if first == CEC_TV {
        CEC_AUDIO_SYSTEM
    } else {
        CEC_TV
    };
    let e1 = match ask(first) {
        Ok(a) => return (Ok(a), Some(first)),
        Err(e) => e,
    };
    match ask(second) {
        Ok(a) => (Ok(a), Some(second)),
        Err(e2) => (Err(anyhow::anyhow!("{e1:#}; {e2:#}")), None),
    }
}

/// A TV whose sound wasn't said is asked it again this long after (each ask can take another
/// second), or once after a key press ([`audio_due`]).
pub const AUDIO_ASK_QUIET: Duration = Duration::from_secs(600);

/// Whether a TV's sound is asked now: always while it is said (or it wasn't asked yet); where
/// it wasn't (`quiet`: since when, and whether it was asked again since), again
/// [`AUDIO_ASK_QUIET`] later, or once after a key press (`after_key`).
pub fn audio_due(quiet: Option<(Instant, bool)>, after_key: bool) -> bool {
    match quiet {
        None => true,
        Some((since, _)) if since.elapsed() >= AUDIO_ASK_QUIET => true,
        Some((_, asked_again)) => after_key && !asked_again,
    }
}

/// How long `POST tv` waits for a TV it asked on (or to this input) to say it is on before
/// the volume or mute keys that follow (a TV still coming on drops them).
pub const TV_ON_WITHIN: Duration = Duration::from_secs(4);
/// How often it is asked meanwhile.
const TV_ON_ASK_EVERY: Duration = Duration::from_millis(500);

/// Why a box can't reach any TV (no adapter; Windows has none).
pub const NO_CEC: &str = "no HDMI-CEC on this box (it needs Linux and a CEC adapter: a \
                          graphics card's own or a USB one)";

/// No CEC (not Linux, or tests).
pub struct NoCec;

impl Cec for NoCec {
    fn adapters(&self) -> Vec<CecAdapter> {
        Vec::new()
    }
    fn wake(&self, _: &str) -> anyhow::Result<()> {
        anyhow::bail!("no HDMI-CEC on this box")
    }
    fn standby(&self, _: &str) -> anyhow::Result<()> {
        anyhow::bail!("no HDMI-CEC on this box")
    }
    fn input(&self, _: &str) -> anyhow::Result<()> {
        anyhow::bail!("no HDMI-CEC on this box")
    }
    fn power_status(&self, _: &str) -> anyhow::Result<MosaicTvPower> {
        anyhow::bail!("no HDMI-CEC on this box")
    }
    fn volume(&self, _: &str, _: bool, _: u8) -> anyhow::Result<()> {
        anyhow::bail!("no HDMI-CEC on this box")
    }
    fn mute_key(&self, _: &str) -> anyhow::Result<()> {
        anyhow::bail!("no HDMI-CEC on this box")
    }
    fn mute_set(&self, _: &str, _: bool) -> anyhow::Result<()> {
        anyhow::bail!("no HDMI-CEC on this box")
    }
    fn audio_status(&self, _: &str) -> anyhow::Result<TvAudio> {
        anyhow::bail!("no HDMI-CEC on this box")
    }
}

/// The platform's CEC: IDN's library on Linux, none elsewhere.
pub fn platform_cec() -> Arc<dyn Cec> {
    #[cfg(target_os = "linux")]
    {
        Arc::new(linux::IdnCec::default())
    }
    #[cfg(not(target_os = "linux"))]
    {
        Arc::new(NoCec)
    }
}

/// What keeps a box's displays awake while it runs (Windows: the thread's execution state and
/// the screen saver, lane D11), let go while every screen is meant to be off and taken again
/// when one is switched on. The one seam the power-off path goes through; nothing on Linux.
pub trait DisplayHold: Send + Sync + 'static {
    /// Some screen is meant to be on: keep the displays awake.
    fn take(&self);
    /// Every screen is meant to be off: let the system blank them.
    fn release(&self);
}

/// No hold (Linux: KMS has no screen saver or idle blanking of its own).
pub struct NoHold;

impl DisplayHold for NoHold {
    fn take(&self) {}
    fn release(&self) {}
}

/// How often the TV's power is asked over CEC while nothing is switched.
pub const TV_ASK_EVERY: Duration = Duration::from_secs(60);
/// The adapters are listed again this often.
const ADAPTERS_EVERY: Duration = Duration::from_secs(10);

#[derive(Clone, Debug)]
struct ScreenPower {
    on: bool,
    cec: bool,
    /// The CEC device an admin chose for it (`None`: auto).
    device: Option<String>,
    /// DPMS took the last switch.
    dpms_ok: bool,
    problem: Option<String>,
    /// The TV's answer (`None`: it didn't answer), and when it was asked.
    tv: Option<(Option<MosaicTvPower>, Instant)>,
    /// Why the TV couldn't be asked or didn't answer, the last time.
    tv_error: Option<String>,
    /// Its power before its last change, and when that was (Unix seconds).
    tv_change: Option<(MosaicTvPower, u64)>,
    /// What it was last asked, and when (Unix seconds).
    asked: Option<(MosaicTvAsk, u64)>,
    /// Its sound as it last said it (`None`: it didn't say, or wasn't asked).
    audio: Option<TvAudio>,
    /// Since when its sound isn't said, and whether it was asked again since ([`audio_due`];
    /// `None`: it is said, or it wasn't asked yet).
    audio_quiet: Option<(Instant, bool)>,
}

impl Default for ScreenPower {
    fn default() -> Self {
        ScreenPower {
            on: true,
            cec: false,
            device: None,
            dpms_ok: true,
            problem: None,
            tv: None,
            tv_error: None,
            tv_change: None,
            asked: None,
            audio: None,
            audio_quiet: None,
        }
    }
}

fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// A TV's power as the box's display power: on while on or coming on.
pub fn display_state(tv: MosaicTvPower) -> MosaicPowerState {
    match tv {
        MosaicTvPower::On | MosaicTvPower::TurningOn => MosaicPowerState::On,
        MosaicTvPower::Standby | MosaicTvPower::TurningOff => MosaicPowerState::Standby,
    }
}

/// What a TV's sound went from and to, when it changed between two answers (IDN's `tv` event
/// with `volume` or `muted`).
pub fn audio_changed(before: Option<TvAudio>, now: Option<TvAudio>) -> Option<(TvAudio, TvAudio)> {
    match (before, now) {
        (Some(b), Some(n)) if b != n => Some((b, n)),
        _ => None,
    }
}

/// What a TV's power went from and to, when it changed between two answers (IDN's `tv` event).
pub fn tv_changed(
    before: Option<MosaicTvPower>,
    now: Option<MosaicTvPower>,
) -> Option<(MosaicTvPower, MosaicTvPower)> {
    match (before, now) {
        (Some(b), Some(n)) if b != n => Some((b, n)),
        _ => None,
    }
}

struct Inner {
    /// By connector.
    screens: HashMap<String, ScreenPower>,
    adapters: Option<(Vec<CecAdapter>, Instant)>,
}

/// The box's display power (see the module docs).
pub struct Power {
    source: Arc<dyn DisplaySource>,
    cec: Arc<dyn Cec>,
    hold: Arc<dyn DisplayHold>,
    inner: Mutex<Inner>,
    /// One switch at a time ([`Power::set`]); `inner` is not held across its DPMS and CEC
    /// calls (CEC blocks about a second per TV that doesn't answer), so `GET state` and `GET
    /// box` don't wait for them.
    switching: Mutex<()>,
    /// [`TV_ON_WITHIN`] (shorter in tests).
    tv_on_within: Duration,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

/// The DRM card number of a card's device (`/dev/dri/card1` → 1).
fn card_number(card: &Path) -> Option<u32> {
    card.file_name()?
        .to_str()?
        .strip_prefix("card")?
        .parse()
        .ok()
}

impl Power {
    /// Power for the displays of `source`, with `cec`.
    pub fn new(source: Arc<dyn DisplaySource>, cec: Arc<dyn Cec>) -> Arc<Power> {
        Power::with_hold(source, cec, Arc::new(NoHold))
    }

    /// The same, with the platform's [`DisplayHold`].
    pub fn with_hold(
        source: Arc<dyn DisplaySource>,
        cec: Arc<dyn Cec>,
        hold: Arc<dyn DisplayHold>,
    ) -> Arc<Power> {
        Power::build(source, cec, hold, TV_ON_WITHIN)
    }

    /// The same as [`Power::new`], waiting `within` instead of [`TV_ON_WITHIN`] for a TV to
    /// come on before its keys (tests).
    pub fn with_tv_on_within(
        source: Arc<dyn DisplaySource>,
        cec: Arc<dyn Cec>,
        within: Duration,
    ) -> Arc<Power> {
        Power::build(source, cec, Arc::new(NoHold), within)
    }

    fn build(
        source: Arc<dyn DisplaySource>,
        cec: Arc<dyn Cec>,
        hold: Arc<dyn DisplayHold>,
        tv_on_within: Duration,
    ) -> Arc<Power> {
        Arc::new(Power {
            source,
            cec,
            hold,
            inner: Mutex::new(Inner {
                screens: HashMap::new(),
                adapters: None,
            }),
            switching: Mutex::new(()),
            tv_on_within,
        })
    }

    fn adapters(&self, inner: &mut Inner) -> Vec<CecAdapter> {
        if let Some((a, at)) = &inner.adapters
            && at.elapsed() < ADAPTERS_EVERY
        {
            return a.clone();
        }
        let a = self.cec.adapters();
        inner.adapters = Some((a.clone(), Instant::now()));
        a
    }

    /// The CEC adapters, by device.
    pub fn cec_devices(&self) -> Vec<String> {
        let mut inner = lock(&self.inner);
        self.adapters(&mut inner)
            .into_iter()
            .map(|a| a.path)
            .collect()
    }

    /// Which adapter reaches which screen's display: connector → device. `screens`: (number,
    /// connector, connected).
    fn cec_map(
        &self,
        inner: &mut Inner,
        screens: &[(u32, String, bool)],
    ) -> HashMap<String, String> {
        let adapters = self.adapters(inner);
        let mut map = HashMap::new();
        // A device an admin chose: that screen's, whether the box lists it or not (it may
        // have been plugged in since the list).
        let chosen: HashMap<String, String> = inner
            .screens
            .iter()
            .filter(|(_, sp)| sp.cec)
            .filter_map(|(c, sp)| sp.device.clone().map(|d| (c.clone(), d)))
            .collect();
        if adapters.is_empty() && chosen.is_empty() {
            return map;
        }
        let taken: Vec<&String> = chosen.values().collect();
        let displays = self.source.list();
        let mut loose = Vec::new();
        for a in adapters.iter().filter(|a| !taken.contains(&&a.path)) {
            let wired = a.connector.and_then(|(card, id)| {
                displays
                    .iter()
                    .find(|d| d.connector_id == id && card_number(&d.card) == Some(card))
            });
            match wired {
                Some(d) => {
                    map.insert(d.connector.clone(), a.path.clone());
                }
                None => loose.push(a.path.clone()),
            }
        }
        for (c, d) in &chosen {
            map.insert(c.clone(), d.clone());
        }
        let mut sorted: Vec<&(u32, String, bool)> = screens.iter().filter(|s| s.2).collect();
        sorted.sort_by_key(|s| s.0);
        let mut loose = loose.into_iter();
        for (_, connector, _) in sorted {
            if map.contains_key(connector) {
                continue;
            }
            match loose.next() {
                Some(p) => {
                    map.insert(connector.clone(), p);
                }
                None => break,
            }
        }
        map
    }

    /// `POST power`: switches one screen (`screen`) or all; `cec` switches CEC use for them.
    /// What went wrong is the screen's `problem` in `GET state`, not an error: the box keeps
    /// what it was told either way.
    pub fn set(&self, screens: &Screens, p: &BoxPower) -> Result<(), ApiError> {
        let state = screens.state();
        let all: Vec<(u32, String, bool)> = state
            .screens
            .iter()
            .map(|s| (s.number, s.connector.clone(), s.connected))
            .collect();
        let targets: Vec<&(u32, String, bool)> = match p.screen {
            Some(n) => vec![all.iter().find(|s| s.0 == n).ok_or_else(|| {
                ApiError::new(ErrorCode::NotFound, format!("this box has no screen {n}"))
            })?],
            None => all.iter().collect(),
        };
        let _one_at_a_time = lock(&self.switching);
        let displays = self.source.list();
        let (map, before): (HashMap<String, String>, Vec<ScreenPower>) = {
            let mut inner = lock(&self.inner);
            // The CEC setting first, so the map below has the device chosen now.
            if let Some(c) = p.cec {
                for (_, connector, _) in &targets {
                    let sp = inner.screens.entry(connector.clone()).or_default();
                    sp.cec = c;
                    sp.device = p.cec_device.clone().filter(|d| c && !d.trim().is_empty());
                }
            }
            let map = self.cec_map(&mut inner, &all);
            let before = targets
                .iter()
                .map(|(_, c, _)| inner.screens.get(c).cloned().unwrap_or_default())
                .collect();
            (map, before)
        };
        for ((number, connector, connected), mut sp) in targets.into_iter().zip(before) {
            if let Some(c) = p.cec {
                sp.cec = c;
                sp.device = p.cec_device.clone().filter(|d| c && !d.trim().is_empty());
            }
            sp.on = p.on;
            let mut problems = Vec::new();
            match displays.iter().find(|d| &d.connector == connector) {
                Some(d) => match self.source.set_power(d, p.on) {
                    Ok(()) => sp.dpms_ok = true,
                    Err(e) => {
                        sp.dpms_ok = false;
                        if *connected {
                            problems.push(format!("{e:#}"));
                        }
                    }
                },
                None => sp.dpms_ok = false,
            }
            if sp.cec && *connected {
                match map.get(connector) {
                    Some(dev) => {
                        let r = if p.on {
                            self.cec.wake(dev)
                        } else {
                            self.cec.standby(dev)
                        };
                        if let Err(e) = r {
                            problems.push(format!("HDMI-CEC ({dev}): {e:#}"));
                        }
                    }
                    None => problems.push(
                        "HDMI-CEC: no CEC device for this screen (a USB-CEC adapter adds one)"
                            .into(),
                    ),
                }
            }
            sp.problem = (!problems.is_empty()).then(|| problems.join("; "));
            tracing::info!(display = %connector, screen = number, on = p.on, cec = sp.cec, problem = ?sp.problem, "display power");
            let mut inner = lock(&self.inner);
            let now = inner.screens.entry(connector.clone()).or_default();
            // The TV's latest answer (`ask_tvs` may have stored one meanwhile; it is asked
            // again below, after the switch), so a change is seen against it.
            sp.tv = now.tv;
            sp.tv_error = now.tv_error.clone();
            sp.tv_change = now.tv_change;
            sp.asked = now.asked;
            sp.audio = now.audio;
            sp.audio_quiet = now.audio_quiet;
            *now = sp;
        }
        // Every screen meant to be off: the platform may blank the displays.
        let any_on = {
            let inner = lock(&self.inner);
            all.iter()
                .any(|(_, c, _)| inner.screens.get(c).is_none_or(|sp| sp.on))
        };
        if any_on {
            self.hold.take();
        } else {
            self.hold.release();
        }
        // The TVs' answers after the switch (each asked once; they may still be changing).
        self.ask_tvs(screens, true);
        Ok(())
    }

    /// Asks the TVs of the screens that use CEC for their power, those not asked within
    /// [`TV_ASK_EVERY`] (`now`: all of them). Blocking (about a second per TV that doesn't
    /// answer); called off the API's threads (the hot-plug round).
    pub fn ask_tvs(&self, screens: &Screens, now: bool) {
        let state = screens.state();
        let all: Vec<(u32, String, bool)> = state
            .screens
            .iter()
            .map(|s| (s.number, s.connector.clone(), s.connected))
            .collect();
        let asks: Vec<(String, String)> = {
            let mut inner = lock(&self.inner);
            let map = self.cec_map(&mut inner, &all);
            inner
                .screens
                .iter()
                .filter(|(_, sp)| sp.cec)
                .filter(|(_, sp)| now || sp.tv.is_none_or(|(_, at)| at.elapsed() >= TV_ASK_EVERY))
                .filter_map(|(c, _)| map.get(c).map(|d| (c.clone(), d.clone())))
                .collect()
        };
        for (connector, dev) in asks {
            self.ask_tv(&connector, &dev, false);
        }
    }

    /// Asks one TV its power, and while it is on its sound where that is due ([`audio_due`];
    /// `after_key`: right after a volume or mute key) (blocking), and keeps the answers, a
    /// change of its power (IDN's `tv` event) with its time.
    fn ask_tv(&self, connector: &str, dev: &str, after_key: bool) {
        let r = self.cec.power_status(dev);
        if let Err(e) = &r {
            tracing::debug!(display = %connector, "HDMI-CEC power status: {e:#}");
        }
        // Only a TV that says it is on is asked its sound (in standby it has none to say; one
        // that didn't answer its power would take another second), and one whose sound isn't
        // said only now and then.
        let quiet = lock(&self.inner)
            .screens
            .get(connector)
            .and_then(|sp| sp.audio_quiet);
        let audio: Option<Option<TvAudio>> = (matches!(r, Ok(MosaicTvPower::On))
            && audio_due(quiet, after_key))
        .then(|| {
            self.cec
                .audio_status(dev)
                .map_err(|e| tracing::debug!(display = %connector, "HDMI-CEC audio status: {e:#}"))
                .ok()
        });
        let mut inner = lock(&self.inner);
        let Some(sp) = inner.screens.get_mut(connector) else {
            return;
        };
        let before = sp.tv.and_then(|(p, _)| p);
        let now = r.as_ref().ok().copied();
        if let Some((was, to)) = tv_changed(before, now) {
            tracing::info!(display = %connector, ?was, ?to, "tv");
            sp.tv_change = Some((was, unix_now()));
        }
        match audio {
            Some(Some(a)) => {
                if let Some((was, to)) = audio_changed(sp.audio, Some(a)) {
                    tracing::info!(display = %connector, was_volume = ?was.volume, volume = ?to.volume, was_muted = was.muted, muted = to.muted, "tv");
                }
                sp.audio = Some(a);
                sp.audio_quiet = None;
            }
            Some(None) => {
                sp.audio = None;
                sp.audio_quiet = Some(match sp.audio_quiet {
                    // Asked again after a key press: not again until its time.
                    Some((since, _)) if since.elapsed() < AUDIO_ASK_QUIET => (since, true),
                    _ => (Instant::now(), false),
                });
            }
            // Not asked: not on, or its sound isn't said (already `None` then).
            None => sp.audio = None,
        }
        sp.tv_error = r.err().map(|e| format!("HDMI-CEC ({dev}): {e:#}"));
        sp.tv = Some((now, Instant::now()));
    }

    /// The TV's power as last answered (`None`: it didn't answer, or wasn't asked).
    fn tv_power(&self, connector: &str) -> Option<MosaicTvPower> {
        lock(&self.inner)
            .screens
            .get(connector)
            .and_then(|sp| sp.tv)
            .and_then(|(p, _)| p)
    }

    /// Waits, up to [`TV_ON_WITHIN`], for the TV on `dev` that was just asked on to say it
    /// is on. `Err`: why the keys that follow are not sent (it still says standby, or that it
    /// is coming on). A TV that doesn't answer isn't waited for: the keys go, as they always
    /// did.
    fn wait_on(&self, dev: &str) -> Result<(), String> {
        let start = Instant::now();
        loop {
            let p = match self.cec.power_status(dev) {
                Ok(MosaicTvPower::On) | Err(_) => return Ok(()),
                Ok(p) => p,
            };
            let left = self.tv_on_within.saturating_sub(start.elapsed());
            if left.is_zero() {
                let what = match p {
                    MosaicTvPower::Standby | MosaicTvPower::TurningOff => "still says standby",
                    _ => "is still coming on",
                };
                return Err(format!(
                    "the TV {what}: its volume and mute keys were not sent (try again in a \
                     moment)"
                ));
            }
            std::thread::sleep(TV_ON_ASK_EVERY.min(left));
        }
    }

    /// `POST tv`: asks screen `t.screen`'s TV (on, standby, or on and to this box's input;
    /// then its volume key; then its mute key), then its power and sound. Keys after on or
    /// input wait for the TV to say it is on ([`TV_ON_WITHIN`]). Mute true or false: the sound
    /// is asked first where it may be said, and the mute key pressed only when it differs;
    /// where it isn't said, *Mute Function* or *Restore Volume Function*. Refused, with why,
    /// where the box has no HDMI-CEC, CEC is off for the screen, no device reaches it, the TV
    /// didn't take a message (the first it didn't take ends it), keys for a TV in standby (it
    /// is asked again first), or a TV asked on that didn't come on in time (its keys not
    /// sent).
    pub fn tv(&self, screens: &Screens, t: &BoxTv) -> Result<(), ApiError> {
        let bad = |m: String| ApiError::new(ErrorCode::BadRequest, m);
        t.tv.check().map_err(bad)?;
        let state = screens.state();
        let all: Vec<(u32, String, bool)> = state
            .screens
            .iter()
            .map(|s| (s.number, s.connector.clone(), s.connected))
            .collect();
        let connector = all
            .iter()
            .find(|s| s.0 == t.screen)
            .map(|s| s.1.clone())
            .ok_or_else(|| {
                ApiError::new(
                    ErrorCode::NotFound,
                    format!("this box has no screen {}", t.screen),
                )
            })?;
        let one_at_a_time = lock(&self.switching);
        let dev = {
            let mut inner = lock(&self.inner);
            if !inner.screens.get(&connector).is_some_and(|sp| sp.cec) {
                return Err(bad("HDMI-CEC is off for this screen".into()));
            }
            let map = self.cec_map(&mut inner, &all);
            match map.get(&connector) {
                Some(d) => d.clone(),
                None if self.adapters(&mut inner).is_empty() => return Err(bad(NO_CEC.into())),
                None => {
                    return Err(bad(
                        "no HDMI-CEC device for this screen (a USB-CEC adapter adds one)".into(),
                    ));
                }
            }
        };
        let refused = |e: anyhow::Error| bad(format!("HDMI-CEC ({dev}): {e:#}"));
        if let Some(ask) = t.tv.ask() {
            match ask {
                MosaicTvAsk::On => self.cec.wake(&dev),
                MosaicTvAsk::Standby => self.cec.standby(&dev),
                MosaicTvAsk::Input => self.cec.input(&dev),
            }
            .map_err(refused)?;
            tracing::info!(display = %connector, ?ask, device = %dev, "tv_asked");
            if let Some(sp) = lock(&self.inner).screens.get_mut(&connector) {
                sp.asked = Some((ask, unix_now()));
            }
            // Keys right after on are lost while the TV is still coming on.
            if t.tv.asks_sound()
                && ask != MosaicTvAsk::Standby
                && let Err(why) = self.wait_on(&dev)
            {
                drop(one_at_a_time);
                self.ask_tv(&connector, &dev, false);
                return Err(bad(format!("HDMI-CEC ({dev}): {why}")));
            }
        } else if t.tv.asks_sound()
            && matches!(
                self.tv_power(&connector),
                Some(MosaicTvPower::Standby | MosaicTvPower::TurningOff)
            )
        {
            // A TV in standby takes no keys. It may have been switched on with its remote
            // since it was last asked: asked again first.
            self.ask_tv(&connector, &dev, false);
            if matches!(
                self.tv_power(&connector),
                Some(MosaicTvPower::Standby | MosaicTvPower::TurningOff)
            ) {
                return Err(bad(format!(
                    "HDMI-CEC ({dev}): the TV is off (standby), so its volume and mute keys do \
                     nothing: turn it on first"
                )));
            }
        }
        if let Some(v) = t.tv.volume {
            let steps = t.tv.steps();
            self.cec
                .volume(&dev, v == MosaicTvVolume::Up, steps)
                .map_err(refused)?;
            tracing::info!(display = %connector, volume = ?v, steps, device = %dev, "tv_asked");
        }
        if let Some(m) = t.tv.mute {
            let pressed = match m {
                MosaicTvMute::Toggle => {
                    self.cec.mute_key(&dev).map_err(refused)?;
                    "mute key"
                }
                MosaicTvMute::Muted | MosaicTvMute::Unmuted => {
                    let want = m == MosaicTvMute::Muted;
                    match self.sound_now(&connector, &dev) {
                        Some(a) if a.muted == want => "none",
                        Some(_) => {
                            self.cec.mute_key(&dev).map_err(refused)?;
                            "mute key"
                        }
                        // It doesn't say: the keys that set it either way.
                        None => {
                            self.cec.mute_set(&dev, want).map_err(refused)?;
                            if want {
                                "mute function"
                            } else {
                                "restore volume function"
                            }
                        }
                    }
                }
            };
            tracing::info!(display = %connector, mute = ?m, pressed, device = %dev, "tv_asked");
        }
        // What it says now (it may still be changing: the next asks follow it). Not one at a
        // time with switches: the hot-plug round asks the same way meanwhile.
        drop(one_at_a_time);
        self.ask_tv(&connector, &dev, t.tv.asks_sound());
        Ok(())
    }

    /// The TV's sound now, for mute true or false: asked where it may be said ([`audio_due`]);
    /// `None`: it isn't (a TV known not to say isn't asked again, another second).
    fn sound_now(&self, connector: &str, dev: &str) -> Option<TvAudio> {
        let quiet = lock(&self.inner)
            .screens
            .get(connector)
            .and_then(|sp| sp.audio_quiet);
        if !audio_due(quiet, false) {
            return None;
        }
        match self.cec.audio_status(dev) {
            Ok(a) => Some(a),
            Err(e) => {
                tracing::debug!(display = %connector, "HDMI-CEC audio status: {e:#}");
                // Just asked: not again after this key press.
                if let Some(sp) = lock(&self.inner).screens.get_mut(connector) {
                    sp.audio = None;
                    sp.audio_quiet = Some((Instant::now(), true));
                }
                None
            }
        }
    }

    /// Puts each screen's power into `GET state`'s screens.
    pub fn fill(&self, state: &mut BoxState) {
        let all: Vec<(u32, String, bool)> = state
            .screens
            .iter()
            .map(|s| (s.number, s.connector.clone(), s.connected))
            .collect();
        let mut inner = lock(&self.inner);
        let map = self.cec_map(&mut inner, &all);
        let devices: Vec<String> = self
            .adapters(&mut inner)
            .into_iter()
            .map(|a| a.path)
            .collect();
        for s in &mut state.screens {
            let sp = inner.screens.get(&s.connector).cloned().unwrap_or_default();
            let device = map.get(&s.connector).cloned();
            let used = sp.cec && device.is_some();
            let tv = sp
                .tv
                .filter(|_| used)
                .and_then(|(st, _)| st)
                .map(display_state);
            let tv_view = used.then(|| MosaicTv {
                power: sp.tv.and_then(|(p, _)| p),
                error: sp.tv_error.clone(),
                was: sp.tv_change.map(|c| c.0),
                changed_at: sp.tv_change.map(|c| c.1),
                asked: sp.asked.map(|a| a.0),
                asked_at: sp.asked.map(|a| a.1),
                volume: sp.audio.and_then(|a| a.volume),
                muted: sp.audio.map(|a| a.muted),
            });
            let state = match tv {
                Some(st) => st,
                None if !s.connected || !sp.dpms_ok => MosaicPowerState::Unknown,
                None if sp.on => MosaicPowerState::On,
                None => MosaicPowerState::Standby,
            };
            s.power = Some(BoxScreenPower {
                on: sp.on,
                state,
                cec_device: device,
                cec: sp.cec,
                cec_set: sp.device.clone().filter(|_| sp.cec),
                cec_devices: devices.clone(),
                tv: tv_view,
                problem: sp.problem.clone(),
            });
        }
    }
}

#[cfg(target_os = "linux")]
pub mod linux {
    //! HDMI-CEC by IDN's `idn-cec` library (its `docs/HOSTING.md` §4), which speaks to the
    //! Linux kernel's `/dev/cecN`: the adapters, the TV on, to this input, to standby, its
    //! power, the volume and mute keys and its sound. An adapter with no logical address
    //! takes a Playback one at the first ask, and the TV shows the box as [`NAME`].
    //!
    //! Two messages the library doesn't have are sent over its [`Bus`], as it sends its own:
    //! the sound asked of the Audio System ([`audio_of_system`]: a sound bar or receiver says
    //! it where the TV doesn't), and the *Mute Function* and *Restore Volume Function* keys
    //! ([`mute_function`]).

    use super::{CecAdapter, MosaicTvPower, TvAudio};
    use idn_cec::{Adapter, Bus};
    use std::collections::HashMap;
    use std::path::Path;
    use std::sync::Mutex;

    /// The name a TV shows for the box.
    pub const NAME: &str = "Vesper";

    const TV: u8 = super::CEC_TV;
    const AUDIO_SYSTEM: u8 = super::CEC_AUDIO_SYSTEM;
    const OP_USER_CONTROL_PRESSED: u8 = 0x44;
    const OP_USER_CONTROL_RELEASED: u8 = 0x45;
    const OP_GIVE_AUDIO_STATUS: u8 = 0x71;
    const OP_REPORT_AUDIO_STATUS: u8 = 0x7a;
    const UI_MUTE_FUNCTION: u8 = 0x65;
    const UI_RESTORE_VOLUME_FUNCTION: u8 = 0x66;

    /// The box's HDMI-CEC adapters, by IDN's library.
    #[derive(Default)]
    pub struct IdnCec {
        /// Per adapter, who said the sound last: the Audio System or the TV
        /// ([`super::audio_from_either`]).
        audio_from: Mutex<HashMap<String, u8>>,
    }

    /// `f` on the adapter `path`, opened for it.
    fn on<T>(path: &str, f: impl FnOnce(&mut dyn Bus) -> Result<T, String>) -> anyhow::Result<T> {
        let mut a = Adapter::open(Path::new(path), NAME).map_err(anyhow::Error::msg)?;
        f(&mut a).map_err(anyhow::Error::msg)
    }

    /// IDN's word for a TV's power as ours.
    pub fn power_of(p: idn_cec::Power) -> MosaicTvPower {
        match p {
            idn_cec::Power::On => MosaicTvPower::On,
            idn_cec::Power::Standby => MosaicTvPower::Standby,
            idn_cec::Power::TurningOn => MosaicTvPower::TurningOn,
            idn_cec::Power::TurningOff => MosaicTvPower::TurningOff,
        }
    }

    /// *Report Audio Status*'s operand: the mute bit on top, the volume (0–100; 0x7f: unknown)
    /// below it.
    pub fn audio_of(status: u8) -> TvAudio {
        let v = status & 0x7f;
        TvAudio {
            volume: (v <= 100).then_some(v),
            muted: status & 0x80 != 0,
        }
    }

    /// *Give Audio Status* to the Audio System (a sound bar or receiver): its *Report Audio
    /// Status*.
    pub fn audio_of_system(bus: &mut dyn Bus) -> Result<TvAudio, String> {
        let me = bus.own()?;
        let m = bus
            .send(
                &[me << 4 | AUDIO_SYSTEM, OP_GIVE_AUDIO_STATUS],
                Some(OP_REPORT_AUDIO_STATUS),
            )
            .map_err(|e| {
                if e == idn_cec::REFUSED {
                    "the sound system doesn't say its volume".to_string()
                } else {
                    format!("the sound system: {e}")
                }
            })?;
        match m.as_slice() {
            [_, OP_REPORT_AUDIO_STATUS, status, ..] => Ok(audio_of(*status)),
            _ => Err("a short answer from the sound system".into()),
        }
    }

    /// The remote's *Mute Function* (`muted`) or *Restore Volume Function* key to the TV,
    /// pressed and let go.
    pub fn mute_function(bus: &mut dyn Bus, muted: bool) -> Result<(), String> {
        let key = if muted {
            UI_MUTE_FUNCTION
        } else {
            UI_RESTORE_VOLUME_FUNCTION
        };
        let me = bus.own()?;
        bus.send(&[me << 4 | TV, OP_USER_CONTROL_PRESSED, key], None)?;
        bus.send(&[me << 4 | TV, OP_USER_CONTROL_RELEASED], None)?;
        Ok(())
    }

    impl super::Cec for IdnCec {
        fn adapters(&self) -> Vec<CecAdapter> {
            idn_cec::adapters()
                .into_iter()
                .map(|a| CecAdapter {
                    connector: Adapter::open(&a.device, NAME)
                        .ok()
                        .and_then(|a| a.connector()),
                    path: a.device.to_string_lossy().to_string(),
                })
                .collect()
        }

        fn wake(&self, path: &str) -> anyhow::Result<()> {
            on(path, |b| idn_cec::on(b, false))
        }

        fn standby(&self, path: &str) -> anyhow::Result<()> {
            on(path, idn_cec::standby)
        }

        fn input(&self, path: &str) -> anyhow::Result<()> {
            on(path, |b| idn_cec::on(b, true))
        }

        fn power_status(&self, path: &str) -> anyhow::Result<MosaicTvPower> {
            on(path, idn_cec::power).map(power_of)
        }

        fn volume(&self, path: &str, up: bool, steps: u8) -> anyhow::Result<()> {
            on(path, |b| idn_cec::volume(b, up, u32::from(steps)))
        }

        fn mute_key(&self, path: &str) -> anyhow::Result<()> {
            on(path, |b| idn_cec::mute(b, None)).map(|_| ())
        }

        fn mute_set(&self, path: &str, muted: bool) -> anyhow::Result<()> {
            on(path, |b| mute_function(b, muted))
        }

        fn audio_status(&self, path: &str) -> anyhow::Result<TvAudio> {
            let mut a = Adapter::open(Path::new(path), NAME).map_err(anyhow::Error::msg)?;
            let known = super::lock(&self.audio_from).get(path).copied();
            let (r, from) = super::audio_from_either(known, |to| {
                if to == AUDIO_SYSTEM {
                    audio_of_system(&mut a).map_err(anyhow::Error::msg)
                } else {
                    idn_cec::audio(&mut a)
                        .map(|s| TvAudio {
                            volume: s.volume,
                            muted: s.muted,
                        })
                        .map_err(anyhow::Error::msg)
                }
            });
            let mut kept = super::lock(&self.audio_from);
            match from {
                Some(a) => {
                    kept.insert(path.to_string(), a);
                }
                None => {
                    kept.remove(path);
                }
            }
            r
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use crate::power::Cec;

        /// A bus that keeps what it was sent and answers from a list.
        struct Wire {
            phys: u16,
            sent: Vec<Vec<u8>>,
            /// An answer per opcode asked (`Err`: refused).
            says: HashMap<u8, Result<Vec<u8>, String>>,
        }

        impl Wire {
            fn new() -> Wire {
                Wire {
                    phys: 0x1000,
                    sent: Vec::new(),
                    says: HashMap::new(),
                }
            }
        }

        impl Bus for Wire {
            fn phys(&mut self) -> Result<u16, String> {
                Ok(self.phys)
            }
            fn own(&mut self) -> Result<u8, String> {
                Ok(4)
            }
            fn send(&mut self, msg: &[u8], reply: Option<u8>) -> Result<Vec<u8>, String> {
                self.sent.push(msg.to_vec());
                match reply {
                    None => Ok(Vec::new()),
                    Some(_) => self
                        .says
                        .get(&msg[1])
                        .cloned()
                        .unwrap_or_else(|| Err(idn_cec::REFUSED.to_string())),
                }
            }
        }

        #[test]
        fn power_reads_with_its_transitions() {
            use crate::power::display_state;
            use protocol::mosaic::MosaicPowerState;
            assert_eq!(power_of(idn_cec::Power::On), MosaicTvPower::On);
            assert_eq!(power_of(idn_cec::Power::Standby), MosaicTvPower::Standby);
            assert_eq!(
                display_state(power_of(idn_cec::Power::TurningOn)),
                MosaicPowerState::On
            );
            assert_eq!(
                display_state(power_of(idn_cec::Power::TurningOff)),
                MosaicPowerState::Standby
            );
            // The library's own asks, as the box makes them: on and to this input, standby,
            // the power asked.
            let mut w = Wire::new();
            idn_cec::on(&mut w, true).unwrap();
            assert_eq!(w.sent, [vec![0x40, 0x04], vec![0x4f, 0x82, 0x10, 0x00]]);
            let mut w = Wire::new();
            idn_cec::standby(&mut w).unwrap();
            assert_eq!(w.sent, [vec![0x40, 0x36]]);
            let mut w = Wire::new();
            w.says.insert(0x8f, Ok(vec![0x04, 0x90, 1]));
            assert_eq!(
                idn_cec::power(&mut w).map(power_of),
                Ok(MosaicTvPower::Standby)
            );
            // No TV on the cable: said, nothing sent.
            let mut w = Wire::new();
            w.phys = idn_cec::NO_PHYS;
            assert!(idn_cec::on(&mut w, false).is_err());
            assert!(w.sent.is_empty());
        }

        #[test]
        fn audio_status_reads_volume_and_mute() {
            assert_eq!(
                audio_of(35),
                TvAudio {
                    volume: Some(35),
                    muted: false
                }
            );
            assert_eq!(
                audio_of(0x80 | 20),
                TvAudio {
                    volume: Some(20),
                    muted: true
                }
            );
            // 0x7f: it doesn't know its volume; the mute bit still says.
            assert_eq!(
                audio_of(0xff),
                TvAudio {
                    volume: None,
                    muted: true
                }
            );
            assert_eq!(audio_of(101).volume, None);
        }

        #[test]
        fn the_sound_system_is_asked_its_sound() {
            // Bug run 7: the sound asked of the Audio System (its follower), not only of the TV.
            let mut w = Wire::new();
            w.says.insert(0x71, Ok(vec![0x54, 0x7a, 0x80 | 12]));
            assert_eq!(
                audio_of_system(&mut w),
                Ok(TvAudio {
                    volume: Some(12),
                    muted: true
                })
            );
            assert_eq!(w.sent, [vec![0x45, 0x71]]);
            let mut w = Wire::new();
            assert_eq!(
                audio_of_system(&mut w).unwrap_err(),
                "the sound system doesn't say its volume"
            );
            w.says.insert(0x71, Ok(vec![0x54, 0x7a]));
            assert!(audio_of_system(&mut w).unwrap_err().contains("short"));
            // The TV itself, by the library: to the TV's address.
            let mut w = Wire::new();
            w.says.insert(0x71, Ok(vec![0x04, 0x7a, 30]));
            let a = idn_cec::audio(&mut w).unwrap();
            assert_eq!((a.volume, a.muted), (Some(30), false));
            assert_eq!(w.sent, [vec![0x40, 0x71]]);
        }

        #[test]
        fn keys_are_pressed_and_let_go() {
            // Bug run 7: mute either way where the sound isn't said.
            let mut w = Wire::new();
            mute_function(&mut w, true).unwrap();
            mute_function(&mut w, false).unwrap();
            assert_eq!(
                w.sent,
                [
                    vec![0x40, 0x44, 0x65],
                    vec![0x40, 0x45],
                    vec![0x40, 0x44, 0x66],
                    vec![0x40, 0x45]
                ]
            );
            // The library's: volume twice, and the mute key with nothing asked first.
            let mut w = Wire::new();
            idn_cec::volume(&mut w, true, 2).unwrap();
            assert_eq!(w.sent.len(), 4);
            assert_eq!(w.sent[0], [0x40, 0x44, 0x41]);
            assert_eq!(w.sent[1], [0x40, 0x45]);
            let mut w = Wire::new();
            idn_cec::volume(&mut w, false, 1).unwrap();
            assert_eq!(w.sent[0], [0x40, 0x44, 0x42]);
            let mut w = Wire::new();
            assert_eq!(idn_cec::mute(&mut w, None), Ok(true));
            assert_eq!(w.sent, [vec![0x40, 0x44, 0x43], vec![0x40, 0x45]]);
        }

        #[test]
        fn a_device_that_is_no_adapter_fails_with_a_sentence() {
            let dir = std::env::temp_dir().join(format!("vesper-cec-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            let f = dir.join("cec0");
            std::fs::write(&f, b"").unwrap();
            let path = f.to_string_lossy().to_string();
            let cec = IdnCec::default();
            assert!(cec.standby(&path).is_err());
            assert!(cec.input(&path).is_err());
            assert!(cec.volume(&path, true, 2).is_err());
            assert!(cec.audio_status(&path).is_err());
            assert!(cec.mute_set(&path, true).is_err());
            assert!(cec.power_status("/nonexistent/cec9").is_err());
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
}
