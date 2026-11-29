//! The box's screens: every connected connector of the display source is a screen, numbered
//! and kept by connector name in `screens.json` ([`crate::state`]) with its feed and
//! settings. [`Screens::refresh`] follows hot-plug: a screen whose display goes is reported
//! disconnected (kept, settings and all) and starts again with its feed when it comes back.
//!
//! What shows a screen is an [`Engine`] (the real one renders received pictures on the GPU:
//! [`crate::player`]); the bookkeeping here runs the same with a fake one in tests.

use crate::state::{self, ScreensFile};
use displays::{Display, DisplaySource};
use model::DisplayMode;
use protocol::mosaic::{MosaicScreenStatus, MosaicSync};
use protocol::mosaic_box::{
    BoxFeed, BoxScreen, BoxScreenSettings, BoxScreenStats, BoxSettings, BoxState,
};
use protocol::{ApiError, ErrorCode};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// What a screen is doing, as its engine reports it.
#[derive(Clone, Debug, PartialEq)]
pub struct ShowStatus {
    /// `idle`, `connecting`, `showing` (playing), `lost`, `fallback`, `error`.
    pub status: MosaicScreenStatus,
    /// Its figures (none: no feed yet).
    pub stats: Option<BoxScreenStats>,
    /// What is wrong, for people.
    pub problem: Option<String>,
    /// Its frame sync (a wall's tile, once its receiver has figures).
    pub sync: Option<MosaicSync>,
}

/// A screen being shown ([`Engine::start`]); dropping it takes the picture down.
pub trait Showing: Send {
    /// Shows another source (none: black).
    fn set_feed(&mut self, feed: Option<String>);
    /// New fit, rotation or overscan (the mode is the engine's to restart for).
    fn set_settings(&mut self, settings: &BoxScreenSettings);
    /// What it is doing now.
    fn status(&self) -> ShowStatus;
    /// A JPEG of what it shows, `width` px wide (none: nothing shown yet, or black).
    fn thumbnail(&self, width: u32) -> Option<Vec<u8>>;
    /// Shows the identify label (`lines`: the first large) over its picture until `until`.
    fn identify(&mut self, _lines: Vec<String>, _until: Instant) {}
    /// Puts a test pattern up (until `until`; none: until taken down) or takes it down.
    fn set_test_pattern(&mut self, _on: bool, _until: Option<Instant>) {}
    /// A test pattern is up.
    fn test_pattern_up(&self) -> bool {
        false
    }
}

/// Starts showing screens.
pub trait Engine: Send + Sync + 'static {
    /// Shows `feed` on `display` in `mode` with `settings`.
    fn start(
        &self,
        display: &Display,
        mode: DisplayMode,
        feed: Option<String>,
        settings: &BoxScreenSettings,
    ) -> anyhow::Result<Box<dyn Showing>>;
}

struct Running {
    mode: DisplayMode,
    show: Box<dyn Showing>,
}

struct Inner {
    file: ScreensFile,
    list: Vec<Display>,
    running: HashMap<String, Running>,
    /// Why a connected screen isn't shown (it couldn't start), and when it last tried, by
    /// connector.
    failed: HashMap<String, (String, Instant)>,
    /// How long a screen that couldn't start waits before it is tried again with the same
    /// display list ([`RETRY_FAILED`]).
    retry_failed: Duration,
    /// Counts the changes to `file`: a snapshot's number orders the saves.
    generation: u64,
}

impl Inner {
    /// `file` as changed now, numbered for [`Screens::save`].
    fn snapshot(&mut self) -> (u64, ScreensFile) {
        self.generation += 1;
        (self.generation, self.file.clone())
    }
}

/// The box's screens (see the module docs).
pub struct Screens {
    source: Arc<dyn DisplaySource>,
    engine: Arc<dyn Engine>,
    path: PathBuf,
    inner: Mutex<Inner>,
    /// The newest snapshot saved; held while saving, so saves run one at a time and an
    /// older snapshot never overwrites a newer one.
    saved: Mutex<u64>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

/// The longest overscan, percent.
pub const MAX_OVERSCAN: f32 = 20.0;
/// The longest hold of the last picture, seconds.
pub const MAX_FALLBACK_AFTER: u32 = 3600;
/// A screen that couldn't start is tried again this often while nothing else changes (the
/// reason may pass: another program lets go of the display card).
pub const RETRY_FAILED: Duration = Duration::from_secs(30);

impl Screens {
    /// The screens of `source`, kept in `state_dir/screens.json`, shown by `engine`. Shows
    /// the saved feeds of the screens connected now.
    pub fn new(
        source: Arc<dyn DisplaySource>,
        engine: Arc<dyn Engine>,
        state_dir: impl Into<PathBuf>,
    ) -> Arc<Screens> {
        let path = state_dir.into().join(state::SCREENS_FILE);
        let file = state::load(&path);
        let s = Arc::new(Screens {
            source,
            engine,
            path,
            inner: Mutex::new(Inner {
                file,
                list: Vec::new(),
                running: HashMap::new(),
                failed: HashMap::new(),
                retry_failed: RETRY_FAILED,
                generation: 0,
            }),
            saved: Mutex::new(0),
        });
        s.refresh();
        s
    }

    /// The display source's name (`kms`, `window`, …).
    pub fn backend(&self) -> &'static str {
        self.source.backend()
    }

    /// Why the display source can't show anything here, if it can't.
    pub fn problem(&self) -> Option<String> {
        self.source.problem()
    }

    /// Saves snapshot `generation` of the file, unless a newer one is saved already. Called
    /// after `inner` is let go (the write waits for the disk).
    pub(crate) fn save(&self, (generation, file): (u64, ScreensFile)) {
        let mut saved = lock(&self.saved);
        if generation <= *saved {
            return;
        }
        match state::save(&self.path, &file) {
            Ok(()) => *saved = generation,
            Err(e) => tracing::warn!("saving {}: {e}", self.path.display()),
        }
    }

    /// Lists the displays again and starts, restarts or stops screens to match (hot-plug,
    /// a new mode). Returns whether anything changed.
    pub fn refresh(&self) -> bool {
        let list = self.source.list();
        let mut inner = lock(&self.inner);
        let listed_changed = inner.list != list;
        inner.list = list.clone();
        let mut file_changed = false;
        let mut changed = listed_changed;
        for d in list.iter().filter(|d| d.connected) {
            if !inner.file.screens.contains_key(&d.connector) {
                inner.file.entry(&d.connector);
                file_changed = true;
                tracing::info!(display = %d.connector, "a new screen");
            }
        }
        // Stop what no longer has its display, or no longer has its mode.
        let wanted: HashMap<String, Option<DisplayMode>> = list
            .iter()
            .filter(|d| d.connected)
            .map(|d| {
                let s = &inner.file.screens[&d.connector];
                (d.connector.clone(), d.resolve_mode(s.settings.mode))
            })
            .collect();
        let gone: Vec<String> = inner
            .running
            .iter()
            .filter(|(c, r)| wanted.get(*c).copied().flatten() != Some(r.mode))
            .map(|(c, _)| c.clone())
            .collect();
        for c in gone {
            tracing::info!(display = %c, "screen stopped (display unplugged or mode changed)");
            inner.running.remove(&c);
            changed = true;
        }
        inner.failed.retain(|c, _| wanted.contains_key(c));
        // Start what has a display and isn't running.
        for d in list.iter().filter(|d| d.connected) {
            if inner.running.contains_key(&d.connector) {
                continue;
            }
            let Some(mode) = wanted[&d.connector] else {
                inner.failed.insert(
                    d.connector.clone(),
                    ("the display reports no modes".into(), Instant::now()),
                );
                continue;
            };
            let retry = inner.retry_failed;
            if !listed_changed
                && inner
                    .failed
                    .get(&d.connector)
                    .is_some_and(|(_, at)| at.elapsed() < retry)
            {
                // It failed with this display list: tried again when something changes, or
                // after a while.
                continue;
            }
            let saved = inner.file.screens[&d.connector].clone();
            match self
                .engine
                .start(d, mode, saved.feed.clone(), &saved.settings)
            {
                Ok(show) => {
                    tracing::info!(display = %d.connector, mode = %displays::mode_label(mode), feed = ?saved.feed, "screen started");
                    inner.failed.remove(&d.connector);
                    inner
                        .running
                        .insert(d.connector.clone(), Running { mode, show });
                }
                Err(e) => {
                    tracing::warn!(display = %d.connector, "screen couldn't start: {e:#}");
                    inner
                        .failed
                        .insert(d.connector.clone(), (format!("{e:#}"), Instant::now()));
                }
            }
            changed = true;
        }
        if file_changed {
            let f = inner.snapshot();
            drop(inner);
            self.save(f);
        }
        changed || file_changed
    }

    /// How long a screen that couldn't start waits to be tried again (tests).
    #[cfg(test)]
    pub(crate) fn set_retry_failed(&self, every: Duration) {
        lock(&self.inner).retry_failed = every;
    }

    /// Stops every screen (shutdown).
    pub fn stop(&self) {
        lock(&self.inner).running.clear();
    }

    /// `GET state`'s screens, by number.
    pub fn state(&self) -> BoxState {
        let inner = lock(&self.inner);
        let mut screens: Vec<BoxScreen> = inner
            .file
            .screens
            .iter()
            .map(|(connector, saved)| {
                let display = inner
                    .list
                    .iter()
                    .find(|d| &d.connector == connector && d.connected);
                let running = inner.running.get(connector);
                let st = running.map(|r| r.show.status());
                let failed = inner.failed.get(connector).map(|(why, _)| why.clone());
                let (status, problem) = match (&st, display, failed) {
                    (Some(s), _, _) => (s.status, s.problem.clone()),
                    (None, Some(_), Some(why)) => (MosaicScreenStatus::Error, Some(why)),
                    _ => (MosaicScreenStatus::Idle, None),
                };
                BoxScreen {
                    connector: connector.clone(),
                    number: saved.number,
                    name: display
                        .map(|d| d.label().to_string())
                        .unwrap_or_else(|| connector.clone()),
                    connected: display.is_some(),
                    modes: display.map(|d| d.modes.clone()).unwrap_or_default(),
                    current_mode: running.map(|r| r.mode),
                    feed: saved.feed.clone(),
                    settings: saved.settings.clone(),
                    status,
                    problem,
                    test_pattern: running.is_some_and(|r| r.show.test_pattern_up()),
                    sync: st.as_ref().and_then(|s| s.sync.clone()),
                    stats: st.and_then(|s| s.stats),
                    power: None,
                }
            })
            .collect();
        screens.sort_by_key(|s| s.number);
        BoxState {
            screens,
            ..Default::default()
        }
    }

    fn connector(inner: &Inner, screen: u32) -> Result<String, ApiError> {
        inner
            .file
            .connector_of(screen)
            .map(str::to_owned)
            .ok_or_else(|| {
                ApiError::new(
                    ErrorCode::NotFound,
                    format!("this box has no screen {screen}"),
                )
            })
    }

    /// `POST feed`.
    pub fn set_feed(&self, f: &BoxFeed) -> Result<(), ApiError> {
        let feed = f
            .source
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        let mut inner = lock(&self.inner);
        let c = Self::connector(&inner, f.screen)?;
        let saved = inner.file.screens.get_mut(&c).expect("found by number");
        if saved.feed == feed {
            return Ok(());
        }
        saved.feed = feed.clone();
        tracing::info!(display = %c, feed = ?feed, "feed changed");
        if let Some(r) = inner.running.get_mut(&c) {
            r.show.set_feed(feed);
        }
        let file = inner.snapshot();
        drop(inner);
        self.save(file);
        Ok(())
    }

    /// `POST settings`: only the fields sent change. A wall's tile is checked
    /// ([`crate::wall::check`]), and a screen's sound.
    pub fn set_settings(&self, s: &BoxSettings) -> Result<(), ApiError> {
        if let Some(Some(t)) = &s.tile
            && let Some(why) = crate::wall::check(t)
        {
            return Err(ApiError::invalid("tile", why));
        }
        if let Some(Some(sound)) = &s.sound {
            if sound.device.trim().is_empty() {
                return Err(ApiError::invalid("sound", "a sound card is needed"));
            }
            if !sound.volume_db.is_finite() || !(-60.0..=12.0).contains(&sound.volume_db) {
                return Err(ApiError::invalid("sound", "the volume is −60 to 12 dB"));
            }
        }
        if let Some(r) = s.rotation
            && ![0, 90, 180, 270].contains(&r)
        {
            return Err(ApiError::invalid(
                "rotation",
                "rotation is 0, 90, 180 or 270 degrees",
            ));
        }
        if let Some(o) = s.overscan
            && !(0.0..=MAX_OVERSCAN).contains(&o)
        {
            return Err(ApiError::invalid(
                "overscan",
                format!("overscan is 0 to {MAX_OVERSCAN} percent"),
            ));
        }
        if s.fallback_after_seconds
            .is_some_and(|v| v > MAX_FALLBACK_AFTER)
        {
            return Err(ApiError::invalid(
                "fallbackAfterSeconds",
                format!("the last picture is held 0 to {MAX_FALLBACK_AFTER} seconds"),
            ));
        }
        let mut inner = lock(&self.inner);
        let c = Self::connector(&inner, s.screen)?;
        if let Some(Some(m)) = s.mode {
            match inner.list.iter().find(|d| d.connector == c && d.connected) {
                Some(d) if !d.modes.contains(&m) => {
                    return Err(ApiError::invalid(
                        "mode",
                        format!("{} doesn't offer {}", d.label(), displays::mode_label(m)),
                    ));
                }
                _ => {}
            }
        }
        let saved = inner.file.screens.get_mut(&c).expect("found by number");
        let before = saved.settings.clone();
        s.apply(&mut saved.settings);
        if saved.settings == before {
            return Ok(());
        }
        let settings = saved.settings.clone();
        let mode_changed = settings.mode != before.mode;
        if mode_changed {
            // A screen that couldn't start in the old mode is tried in the new one.
            inner.failed.remove(&c);
        }
        if let Some(r) = inner.running.get_mut(&c) {
            r.show.set_settings(&settings);
        }
        let file = inner.snapshot();
        drop(inner);
        self.save(file);
        if mode_changed {
            // Restarts the screen in its new mode.
            self.refresh();
        }
        Ok(())
    }

    /// The running screens `screen` names (none: every running screen); a named screen that
    /// isn't showing is refused.
    fn targets(
        inner: &mut Inner,
        screen: Option<u32>,
    ) -> Result<Vec<(u32, String, &mut Running)>, ApiError> {
        let numbers: HashMap<String, u32> = inner
            .file
            .screens
            .iter()
            .map(|(c, s)| (c.clone(), s.number))
            .collect();
        if let Some(n) = screen {
            let c = Self::connector(inner, n)?;
            if !inner.running.contains_key(&c) {
                return Err(ApiError::new(
                    ErrorCode::Conflict,
                    format!("screen {n} isn't showing anything (its display: {c})"),
                ));
            }
        }
        Ok(inner
            .running
            .iter_mut()
            .filter_map(|(c, r)| {
                let n = *numbers.get(c)?;
                (screen.is_none_or(|s| s == n)).then(|| (n, c.clone(), r))
            })
            .collect())
    }

    /// `POST identify`: the label (the box's `name`, the screen, its display and mode, a wall
    /// tile's place) over the picture of `screen` (none: every screen) for `seconds` (0.5 to
    /// 600; none: [`IDENTIFY_SECONDS`]).
    pub fn identify(
        &self,
        screen: Option<u32>,
        seconds: Option<f32>,
        name: &str,
    ) -> Result<(), ApiError> {
        let secs = seconds.unwrap_or(IDENTIFY_SECONDS);
        if !(0.5..=600.0).contains(&secs) {
            return Err(ApiError::invalid(
                "seconds",
                "identify for 0.5 to 600 seconds",
            ));
        }
        let until = Instant::now() + Duration::from_secs_f32(secs);
        let mut inner = lock(&self.inner);
        let labels: HashMap<String, String> = inner
            .list
            .iter()
            .map(|d| (d.connector.clone(), d.label().to_string()))
            .collect();
        let tiles: HashMap<String, Option<protocol::mosaic::MosaicTile>> = inner
            .file
            .screens
            .iter()
            .map(|(c, s)| (c.clone(), s.settings.mosaic.tile.clone()))
            .collect();
        for (n, c, r) in Self::targets(&mut inner, screen)? {
            let display = labels.get(&c).cloned().unwrap_or_else(|| c.clone());
            let lines = identify_lines(name, n, &c, &display, r.mode, tiles[&c].as_ref());
            r.show.identify(lines, until);
        }
        Ok(())
    }

    /// `POST test_pattern`: up (for `seconds`, 1 to 3600; none: until taken down) or down, on
    /// `screen` (none: every screen).
    pub fn test_pattern(
        &self,
        screen: Option<u32>,
        on: bool,
        seconds: Option<u32>,
    ) -> Result<(), ApiError> {
        if let Some(s) = seconds
            && !(1..=3600).contains(&s)
        {
            return Err(ApiError::invalid(
                "seconds",
                "a test pattern for 1 to 3600 seconds",
            ));
        }
        let until = seconds.map(|s| Instant::now() + Duration::from_secs(s as u64));
        let mut inner = lock(&self.inner);
        for (_, c, r) in Self::targets(&mut inner, screen)? {
            tracing::info!(display = %c, on, "test pattern");
            r.show.set_test_pattern(on, until);
        }
        Ok(())
    }

    /// `GET thumbnail`.
    pub fn thumbnail(&self, screen: u32, width: u32) -> Result<Vec<u8>, ApiError> {
        let inner = lock(&self.inner);
        let c = Self::connector(&inner, screen)?;
        let Some(r) = inner.running.get(&c) else {
            return Err(ApiError::new(
                ErrorCode::Conflict,
                format!("screen {screen} isn't showing anything (its display: {c})"),
            ));
        };
        r.show.thumbnail(width).ok_or_else(|| {
            ApiError::new(
                ErrorCode::Conflict,
                format!("screen {screen} has no picture yet"),
            )
        })
    }
}

/// How long the identify label shows when the call names no time, seconds.
pub const IDENTIFY_SECONDS: f32 = 5.0;

/// The identify label's lines: the screen large, then the box and display, the mode, and a
/// wall tile's place ("Wall R1 C2 of 2×3").
pub fn identify_lines(
    name: &str,
    number: u32,
    connector: &str,
    display: &str,
    mode: DisplayMode,
    tile: Option<&protocol::mosaic::MosaicTile>,
) -> Vec<String> {
    let mut lines = vec![format!("Screen {number}")];
    let what = if display == connector {
        connector.to_string()
    } else {
        format!("{connector} ({display})")
    };
    lines.push(if name.is_empty() {
        what
    } else {
        format!("{name} · {what}")
    });
    lines.push(displays::mode_label(mode));
    if let Some(t) = tile {
        lines.push(format!(
            "Wall R{} C{} of {}×{}",
            t.row + 1,
            t.column + 1,
            t.rows,
            t.columns
        ));
    }
    lines
}

/// A later version's feature, refused with 501.
pub fn not_yet(what: &str) -> ApiError {
    ApiError::new(
        ErrorCode::NotImplemented,
        format!("{what}: not in this version of Vesper Mosaic Display (update the box)"),
    )
}
