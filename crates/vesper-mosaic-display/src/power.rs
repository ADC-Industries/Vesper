//! Display power (`docs/MOSAIC-DISPLAY-PLAN.md` §2 "Power", owner decision 7): `POST power`
//! switches a screen's display off and on with DPMS through the display source
//! ([`DisplaySource::set_power`]: the KMS connector's `DPMS` property on Linux) and, where a
//! screen has it switched on, with HDMI-CEC (the Linux kernel's `/dev/cecN`: *Standby* and
//! *Image View On* to the TV, and *Give Device Power Status* to read whether it is on).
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

/// The platform's CEC: the kernel's on Linux, none elsewhere.
pub fn platform_cec() -> Arc<dyn Cec> {
    #[cfg(target_os = "linux")]
    {
        Arc::new(linux::LinuxCec::new("/dev"))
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
    //! The Linux kernel's CEC API (`linux/cec.h`): one `/dev/cecN` per adapter, used through
    //! its ioctls. The box takes a Playback logical address on an adapter that has none (and
    //! lets it pick its own), else sends as the address it has; an adapter that can't take one
    //! sends as *Unregistered*, which the kernel lets through to the TV.

    use super::{CecAdapter, MosaicTvPower, TvAudio};
    use std::collections::HashMap;
    use std::fs::File;
    use std::os::fd::AsRawFd;
    use std::path::PathBuf;
    use std::sync::Mutex;

    #[repr(C)]
    struct Caps {
        driver: [u8; 32],
        name: [u8; 32],
        available_log_addrs: u32,
        capabilities: u32,
        version: u32,
    }

    #[repr(C)]
    struct LogAddrs {
        log_addr: [u8; 4],
        log_addr_mask: u16,
        cec_version: u8,
        num_log_addrs: u8,
        vendor_id: u32,
        flags: u32,
        osd_name: [u8; 15],
        primary_device_type: [u8; 4],
        log_addr_type: [u8; 4],
        all_device_types: [u8; 4],
        features: [[u8; 12]; 4],
    }

    #[repr(C)]
    struct Msg {
        tx_ts: u64,
        rx_ts: u64,
        len: u32,
        timeout: u32,
        sequence: u32,
        flags: u32,
        msg: [u8; 16],
        reply: u8,
        rx_status: u8,
        tx_status: u8,
        tx_arb_lost_cnt: u8,
        tx_nack_cnt: u8,
        tx_low_drive_cnt: u8,
        tx_error_cnt: u8,
    }

    #[repr(C)]
    struct ConnectorInfo {
        kind: u32,
        raw: [u32; 16],
    }

    // The kernel's sizes (`linux/cec.h`).
    const _: () = assert!(std::mem::size_of::<Caps>() == 76);
    const _: () = assert!(std::mem::size_of::<LogAddrs>() == 92);
    const _: () = assert!(std::mem::size_of::<Msg>() == 56);
    const _: () = assert!(std::mem::size_of::<ConnectorInfo>() == 68);

    const fn ioc(dir: u64, nr: u64, size: usize) -> u64 {
        (dir << 30) | ((size as u64) << 16) | ((b'a' as u64) << 8) | nr
    }
    const READ: u64 = 2;
    const RW: u64 = 3;
    const G_CAPS: u64 = ioc(RW, 0, std::mem::size_of::<Caps>());
    const G_LOG_ADDRS: u64 = ioc(READ, 3, std::mem::size_of::<LogAddrs>());
    const S_LOG_ADDRS: u64 = ioc(RW, 4, std::mem::size_of::<LogAddrs>());
    const TRANSMIT: u64 = ioc(RW, 5, std::mem::size_of::<Msg>());
    const G_CONNECTOR_INFO: u64 = ioc(READ, 10, std::mem::size_of::<ConnectorInfo>());
    const G_PHYS_ADDR: u64 = ioc(READ, 1, std::mem::size_of::<u16>());
    const PHYS_ADDR_INVALID: u16 = 0xffff;
    const BROADCAST: u8 = 0xf;
    const OP_ACTIVE_SOURCE: u8 = 0x82;

    const CAP_LOG_ADDRS: u32 = 1 << 1;
    const CAP_CONNECTOR_INFO: u32 = 1 << 8;
    const CONNECTOR_TYPE_DRM: u32 = 1;
    const TX_STATUS_OK: u8 = 1;
    const RX_STATUS_OK: u8 = 1;
    const RX_STATUS_FEATURE_ABORT: u8 = 1 << 2;
    const LOG_ADDR_INVALID: u8 = 0xff;
    const UNREGISTERED: u8 = 0xf;
    const TV: u8 = super::CEC_TV;
    const AUDIO_SYSTEM: u8 = super::CEC_AUDIO_SYSTEM;

    const OP_IMAGE_VIEW_ON: u8 = 0x04;
    const OP_STANDBY: u8 = 0x36;
    const OP_GIVE_DEVICE_POWER_STATUS: u8 = 0x8f;
    const OP_REPORT_POWER_STATUS: u8 = 0x90;
    const OP_USER_CONTROL_PRESSED: u8 = 0x44;
    const OP_USER_CONTROL_RELEASED: u8 = 0x45;
    const OP_GIVE_AUDIO_STATUS: u8 = 0x71;
    const OP_REPORT_AUDIO_STATUS: u8 = 0x7a;
    // The remote's keys (*UI Command*).
    const UI_VOLUME_UP: u8 = 0x41;
    const UI_VOLUME_DOWN: u8 = 0x42;
    const UI_MUTE: u8 = 0x43;
    const UI_MUTE_FUNCTION: u8 = 0x65;
    const UI_RESTORE_VOLUME_FUNCTION: u8 = 0x66;

    fn ioctl<T>(f: &File, req: u64, arg: &mut T) -> std::io::Result<()> {
        // SAFETY: `arg` is the `#[repr(C)]` struct (or the `u16`) of the kernel's size for
        // `req` (asserted above), valid and exclusively borrowed for the call.
        let r = unsafe { libc::ioctl(f.as_raw_fd(), req as _, arg as *mut T) };
        if r < 0 {
            Err(std::io::Error::last_os_error())
        } else {
            Ok(())
        }
    }

    fn zeroed<T>() -> T {
        // SAFETY: only used for the plain-integer `#[repr(C)]` structs above, for which all
        // zero bytes are a valid value.
        unsafe { std::mem::zeroed() }
    }

    /// The kernel's CEC adapters under a device folder (`/dev`).
    pub struct LinuxCec {
        dev: PathBuf,
        /// Per adapter, who said the sound last: the Audio System or the TV
        /// ([`super::audio_from_either`]).
        audio_from: Mutex<HashMap<String, u8>>,
    }

    impl LinuxCec {
        pub fn new(dev: impl Into<PathBuf>) -> LinuxCec {
            LinuxCec {
                dev: dev.into(),
                audio_from: Mutex::new(HashMap::new()),
            }
        }

        /// *Give Audio Status* to logical address `to`: its *Report Audio Status*.
        fn audio_on(f: &File, to: u8) -> anyhow::Result<TvAudio> {
            let m = Self::send_on(
                f,
                to,
                OP_GIVE_AUDIO_STATUS,
                &[],
                Some(OP_REPORT_AUDIO_STATUS),
            )?;
            // One that doesn't say answers *Feature Abort* (the kernel hands that back).
            if m.rx_status & RX_STATUS_FEATURE_ABORT != 0 || m.msg[1] != OP_REPORT_AUDIO_STATUS {
                anyhow::bail!("{} doesn't say its volume", who(to));
            }
            if m.len < 3 {
                anyhow::bail!("a short answer from {}", who(to));
            }
            Ok(audio_of(m.msg[2]))
        }

        fn open(path: &str) -> anyhow::Result<File> {
            std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .open(path)
                .map_err(|e| anyhow::anyhow!("cannot open {path}: {e}"))
        }

        /// The logical address to send from: the adapter's, else a Playback one it takes now,
        /// else Unregistered.
        fn source(f: &File) -> anyhow::Result<u8> {
            let mut la: LogAddrs = zeroed();
            ioctl(f, G_LOG_ADDRS, &mut la)?;
            if la.num_log_addrs > 0 && la.log_addr[0] != LOG_ADDR_INVALID {
                return Ok(la.log_addr[0]);
            }
            let mut caps: Caps = zeroed();
            ioctl(f, G_CAPS, &mut caps)?;
            if caps.capabilities & CAP_LOG_ADDRS == 0 {
                return Ok(UNREGISTERED);
            }
            let mut want: LogAddrs = zeroed();
            want.cec_version = 5; // CEC 1.4
            want.num_log_addrs = 1;
            want.vendor_id = 0xffff_ffff; // none
            want.osd_name[..6].copy_from_slice(b"Vesper");
            want.log_addr_type[0] = 3; // Playback
            want.primary_device_type[0] = 4; // Playback
            want.all_device_types[0] = 0x10; // Playback
            match ioctl(f, S_LOG_ADDRS, &mut want) {
                Ok(()) if want.log_addr[0] != LOG_ADDR_INVALID => Ok(want.log_addr[0]),
                Ok(()) => Ok(UNREGISTERED),
                Err(e) => {
                    tracing::debug!("HDMI-CEC: no logical address ({e}); sending as Unregistered");
                    Ok(UNREGISTERED)
                }
            }
        }

        fn send(path: &str, opcode: u8, reply: Option<u8>) -> anyhow::Result<Msg> {
            let f = Self::open(path)?;
            Self::send_on(&f, TV, opcode, &[], reply)
        }

        /// The adapter's physical address (where it sits on the HDMI tree: `1.0.0.0`).
        fn phys_addr(f: &File) -> anyhow::Result<u16> {
            let mut pa: u16 = PHYS_ADDR_INVALID;
            ioctl(f, G_PHYS_ADDR, &mut pa)?;
            if pa == PHYS_ADDR_INVALID {
                anyhow::bail!(
                    "the adapter has no physical address (no TV on its HDMI, or a USB adapter \
                     not told where it is plugged)"
                );
            }
            Ok(pa)
        }

        /// *Image View On* to the TV, then *Active Source* (broadcast) with this adapter's
        /// physical address: CEC's "one touch play".
        fn play(path: &str) -> anyhow::Result<()> {
            let f = Self::open(path)?;
            let pa = Self::phys_addr(&f)?;
            Self::send_on(&f, TV, OP_IMAGE_VIEW_ON, &[], None)?;
            Self::send_on(&f, BROADCAST, OP_ACTIVE_SOURCE, &active_source(pa), None).map(|_| ())
        }

        /// The remote's key `key` to the TV `times` times: *User Control Pressed*, then *User
        /// Control Released*, as a remote does.
        fn keys(path: &str, key: u8, times: u8) -> anyhow::Result<()> {
            let f = Self::open(path)?;
            for _ in 0..times {
                Self::send_on(&f, TV, OP_USER_CONTROL_PRESSED, &[key], None)?;
                Self::send_on(&f, TV, OP_USER_CONTROL_RELEASED, &[], None)?;
            }
            Ok(())
        }

        fn send_on(
            f: &File,
            to: u8,
            opcode: u8,
            params: &[u8],
            reply: Option<u8>,
        ) -> anyhow::Result<Msg> {
            let from = Self::source(f)?;
            let mut m: Msg = zeroed();
            let params = &params[..params.len().min(14)];
            m.len = 2 + params.len() as u32;
            m.msg[0] = (from << 4) | to;
            m.msg[1] = opcode;
            m.msg[2..2 + params.len()].copy_from_slice(params);
            if let Some(r) = reply {
                m.reply = r;
                m.timeout = 1000;
            }
            ioctl(f, TRANSMIT, &mut m).map_err(|e| anyhow::anyhow!("{e}"))?;
            if m.tx_status & TX_STATUS_OK == 0 {
                if to == AUDIO_SYSTEM {
                    anyhow::bail!(
                        "no sound system took the message (tx status {:#04x})",
                        m.tx_status
                    );
                }
                anyhow::bail!(
                    "the TV didn't take the message (tx status {:#04x}: no TV, or its CEC is off)",
                    m.tx_status
                );
            }
            if reply.is_some() && m.rx_status & RX_STATUS_OK == 0 {
                anyhow::bail!("{} didn't answer (rx status {:#04x})", who(to), m.rx_status);
            }
            Ok(m)
        }
    }

    /// Who a logical address is, for people.
    fn who(to: u8) -> &'static str {
        if to == AUDIO_SYSTEM {
            "the sound system"
        } else {
            "the TV"
        }
    }

    /// `Report Power Status`'s value (`None`: a value CEC doesn't define).
    pub fn power_of(status: u8) -> Option<MosaicTvPower> {
        match status {
            0 => Some(MosaicTvPower::On),
            1 => Some(MosaicTvPower::Standby),
            2 => Some(MosaicTvPower::TurningOn), // in transition, standby to on
            3 => Some(MosaicTvPower::TurningOff), // in transition, on to standby
            _ => None,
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

    /// *Active Source*'s operand: the physical address, high byte first.
    pub fn active_source(phys: u16) -> [u8; 2] {
        phys.to_be_bytes()
    }

    impl super::Cec for LinuxCec {
        fn adapters(&self) -> Vec<CecAdapter> {
            let Ok(rd) = std::fs::read_dir(&self.dev) else {
                return Vec::new();
            };
            let mut out: Vec<CecAdapter> = rd
                .flatten()
                .filter_map(|e| {
                    let name = e.file_name().to_string_lossy().to_string();
                    let n = name.strip_prefix("cec")?;
                    (!n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
                        .then(|| e.path().to_string_lossy().to_string())
                })
                .map(|path| {
                    let connector = Self::open(&path).ok().and_then(|f| {
                        let mut caps: Caps = zeroed();
                        ioctl(&f, G_CAPS, &mut caps).ok()?;
                        if caps.capabilities & CAP_CONNECTOR_INFO == 0 {
                            return None;
                        }
                        let mut ci: ConnectorInfo = zeroed();
                        ioctl(&f, G_CONNECTOR_INFO, &mut ci).ok()?;
                        (ci.kind == CONNECTOR_TYPE_DRM).then_some((ci.raw[0], ci.raw[1]))
                    });
                    CecAdapter { path, connector }
                })
                .collect();
            out.sort_by(|a, b| a.path.cmp(&b.path));
            out
        }

        fn wake(&self, path: &str) -> anyhow::Result<()> {
            Self::send(path, OP_IMAGE_VIEW_ON, None).map(|_| ())
        }

        fn standby(&self, path: &str) -> anyhow::Result<()> {
            Self::send(path, OP_STANDBY, None).map(|_| ())
        }

        fn input(&self, path: &str) -> anyhow::Result<()> {
            Self::play(path)
        }

        fn power_status(&self, path: &str) -> anyhow::Result<MosaicTvPower> {
            let m = Self::send(
                path,
                OP_GIVE_DEVICE_POWER_STATUS,
                Some(OP_REPORT_POWER_STATUS),
            )?;
            if m.len < 3 {
                anyhow::bail!("a short answer");
            }
            power_of(m.msg[2])
                .ok_or_else(|| anyhow::anyhow!("a power status CEC doesn't define ({})", m.msg[2]))
        }

        fn volume(&self, path: &str, up: bool, steps: u8) -> anyhow::Result<()> {
            Self::keys(path, if up { UI_VOLUME_UP } else { UI_VOLUME_DOWN }, steps)
        }

        fn mute_key(&self, path: &str) -> anyhow::Result<()> {
            Self::keys(path, UI_MUTE, 1)
        }

        fn mute_set(&self, path: &str, muted: bool) -> anyhow::Result<()> {
            let key = if muted {
                UI_MUTE_FUNCTION
            } else {
                UI_RESTORE_VOLUME_FUNCTION
            };
            Self::keys(path, key, 1)
        }

        fn audio_status(&self, path: &str) -> anyhow::Result<TvAudio> {
            let f = Self::open(path)?;
            let known = super::lock(&self.audio_from).get(path).copied();
            let (r, from) = super::audio_from_either(known, |to| Self::audio_on(&f, to));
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

        #[test]
        fn the_ioctl_numbers_are_the_kernels() {
            // From `linux/cec.h` as built on x86-64.
            assert_eq!(G_CAPS, 0xc04c_6100);
            assert_eq!(G_LOG_ADDRS, 0x805c_6103);
            assert_eq!(S_LOG_ADDRS, 0xc05c_6104);
            assert_eq!(TRANSMIT, 0xc038_6105);
            assert_eq!(G_CONNECTOR_INFO, 0x8044_610a);
        }

        #[test]
        fn power_statuses_read_with_their_transitions() {
            assert_eq!(power_of(0), Some(MosaicTvPower::On));
            assert_eq!(power_of(1), Some(MosaicTvPower::Standby));
            assert_eq!(power_of(2), Some(MosaicTvPower::TurningOn));
            assert_eq!(power_of(3), Some(MosaicTvPower::TurningOff));
            assert_eq!(power_of(9), None);
            // As the display's power: on while on or coming on.
            use crate::power::display_state;
            use protocol::mosaic::MosaicPowerState;
            assert_eq!(
                display_state(MosaicTvPower::TurningOn),
                MosaicPowerState::On
            );
            assert_eq!(
                display_state(MosaicTvPower::TurningOff),
                MosaicPowerState::Standby
            );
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
            // 0x7f: the TV doesn't know its volume; the mute bit still says.
            assert_eq!(
                audio_of(0xff),
                TvAudio {
                    volume: None,
                    muted: true
                }
            );
            assert_eq!(audio_of(101).volume, None);
            assert_eq!(
                (OP_USER_CONTROL_PRESSED, OP_USER_CONTROL_RELEASED),
                (0x44, 0x45)
            );
            assert_eq!((UI_VOLUME_UP, UI_VOLUME_DOWN, UI_MUTE), (0x41, 0x42, 0x43));
            assert_eq!((OP_GIVE_AUDIO_STATUS, OP_REPORT_AUDIO_STATUS), (0x71, 0x7a));
            // Bug run 7: mute either way where the sound isn't said; the sound asked of the
            // Audio System (its follower), not only of the TV.
            assert_eq!((UI_MUTE_FUNCTION, UI_RESTORE_VOLUME_FUNCTION), (0x65, 0x66));
            assert_eq!((TV, AUDIO_SYSTEM), (0, 5));
            assert_eq!(who(AUDIO_SYSTEM), "the sound system");
            assert_eq!(who(TV), "the TV");
        }

        #[test]
        fn active_source_names_the_adapters_place() {
            // 1.0.0.0 (the TV's HDMI 1) and 2.1.0.0.
            assert_eq!(active_source(0x1000), [0x10, 0x00]);
            assert_eq!(active_source(0x2100), [0x21, 0x00]);
            assert_eq!(G_PHYS_ADDR, 0x8002_6101);
            assert_eq!(OP_ACTIVE_SOURCE, 0x82);
        }

        #[test]
        fn adapters_are_the_cec_devices_of_the_folder() {
            let dir = std::env::temp_dir().join(format!("vesper-cec-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            for n in ["cec1", "cec0", "cecx", "video0", "cec"] {
                std::fs::write(dir.join(n), b"").unwrap();
            }
            let a = LinuxCec::new(&dir).adapters();
            let names: Vec<String> = a
                .iter()
                .map(|a| a.path.rsplit('/').next().unwrap().to_string())
                .collect();
            assert_eq!(names, ["cec0", "cec1"]);
            // Plain files answer no ioctl: no connector, and sending fails with a sentence.
            assert!(a.iter().all(|a| a.connector.is_none()));
            assert!(LinuxCec::new(&dir).standby(&a[0].path).is_err());
            assert!(LinuxCec::new(&dir).input(&a[0].path).is_err());
            assert!(LinuxCec::new(&dir).volume(&a[0].path, true, 2).is_err());
            assert!(LinuxCec::new(&dir).audio_status(&a[0].path).is_err());
            assert!(LinuxCec::new(&dir).mute_set(&a[0].path, true).is_err());
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
}
