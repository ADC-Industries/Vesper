//! What the signage channels show, from what they are set to show ([`Programme`]) and the
//! documents: the items' turns, the slides built from them, their sounds.
//!
//! Control keeps the programme (`signage.json`, the feeds, the weather: [`crate::signage`]) and
//! the display draws it, so this runs on both sides: the display's [`Playing`] draws the
//! screens, control's says what is on now and next. Both go by the same clock and the same
//! items, so they agree to within a [`TICK`].

use super::{compose, feeds, schedule, tokens, weather};
use crate::data::ShowData;
use crate::lock;
use crate::show::{LayerChange, PlannedSlide, ScreenPlan};
use chrono::{Datelike, Timelike};
use feeds::Row;
use model::{Layer, ScreenKind, Size, Slide, Transition};
use protocol::{
    SignageChannel, SignageContent, SignageFeed, SignageHealth, SignageItem, SignageNow,
    SignageOverride, SignagePlaylist, SignageSettings,
};
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// How often channels are looked at.
pub const TICK: Duration = Duration::from_millis(250);

/// The time, ms since 1970.
pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

/// What the channels show, and what the feeds and the weather say.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Programme {
    /// This server renders the site's signage.
    pub managed: bool,
    /// The channels, playlists, feeds, settings and the override.
    pub stored: Stored,
    /// The feeds' rows and the forecast.
    pub cache: Cache,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Stored {
    pub channels: Vec<SignageChannel>,
    pub playlists: Vec<SignagePlaylist>,
    pub feeds: Vec<SignageFeed>,
    pub settings: SignageSettings,
    #[serde(rename = "override", skip_serializing_if = "Option::is_none")]
    pub over: Option<SignageOverride>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct FeedCache {
    pub columns: Vec<String>,
    pub rows: Vec<Row>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub read_at: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
    /// When it was last tried (ms; not kept: a restart reads every feed again).
    #[serde(skip)]
    pub tried: u64,
    /// Counts the feed's changes: a read started before one is dropped (H02-6).
    #[serde(skip)]
    pub generation: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Cache {
    pub feeds: BTreeMap<String, FeedCache>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub weather: Option<protocol::SignageWeather>,
    #[serde(skip)]
    pub weather_tried: u64,
    /// When the next read is due (ms; 0: at once).
    #[serde(skip)]
    pub weather_next: u64,
    /// Why the last read failed (`None`: it didn't).
    #[serde(skip)]
    pub weather_problem: Option<String>,
    /// Counts changes of the place or unit: a read started before one is dropped (H02-6).
    #[serde(skip)]
    pub weather_generation: u64,
}

/// A channel's playback.
pub struct Player {
    pub playlist: Option<String>,
    pub index: usize,
    pub item: Option<String>,
    pub started: Instant,
    pub change: LayerChange,
    /// Problems already logged (each once).
    pub logged: HashSet<String>,
    pub problem: Option<String>,
}

/// What a channel's screen draws now.
pub struct Frame {
    pub main: Option<(Slide, Size)>,
    /// The screen's size: the zones' canvas.
    pub size: Size,
    pub chrome: Slide,
    pub change: LayerChange,
    pub fingerprint: u64,
}

/// What the channels are doing.
#[derive(Default)]
pub struct Playing {
    pub players: Mutex<HashMap<String, Player>>,
    pub nows: Mutex<HashMap<String, SignageNow>>,
    /// The video items playing with sound now (the last tick's).
    pub sounds: Mutex<crate::element_video::SignageSounds>,
    pub frames: Mutex<HashMap<String, Arc<Frame>>>,
    seq: AtomicU64,
}

impl Programme {
    /// The presentations and media the playlists use.
    pub fn uses(&self) -> crate::bundle::Uses {
        let mut u = crate::bundle::Uses::default();
        for it in self.stored.playlists.iter().flat_map(|l| &l.items) {
            match &it.content {
                SignageContent::Slide { presentation, .. } => {
                    let id = presentation.parse().ok();
                    u.presentations.extend(id.map(model::PresentationId));
                }
                SignageContent::Image { asset } | SignageContent::Video { asset, .. } => {
                    let id = asset.parse().ok();
                    u.assets.extend(id.map(model::MediaAssetId));
                }
                _ => {}
            }
        }
        u
    }

    /// Every item of every playlist as built from `data`, and what else the channels take from
    /// it, by name (for [`crate::shadow`]).
    pub fn shadow_facts(&self, data: &ShowData) -> crate::shadow::Facts {
        let (store, cache) = (&self.stored, &self.cache);
        let wx = wx(cache, &store.settings, now_ms());
        let zone = model::Rect::new(0.0, 0.0, 1920.0, 1080.0);
        let mut out = crate::shadow::Facts::new();
        for (i, it) in store.playlists.iter().flat_map(|l| &l.items).enumerate() {
            let r = compose::item(&it.content, data, None, wx.as_ref(), zone, Size::HD);
            let r = r.map(|(mut s, c)| {
                compose::stamp(&mut s, "shadow");
                let v = crate::element_video::video_elements(&s, &data.content.assets);
                format!("{} {c:?} {v:?}", crate::shadow::json(&s))
            });
            out.insert(format!("signage{i}"), format!("{r:?}"));
            out.insert(format!("signage{i}/title"), title(it, data, store));
        }
        for ch in &store.channels {
            let size = data
                .screens
                .iter()
                .find(|s| matches!(&s.kind, ScreenKind::Signage { channel } if *channel == ch.id))
                .map(|s| s.size);
            out.insert(format!("signage/{}", ch.name), format!("{size:?}"));
        }
        out
    }

    /// The stills of channel `id`'s playlist at `now` for a display box's fallback slideshow
    /// (Mosaic, `docs/MOSAIC-DISPLAY-PLAN.md` §5): every item that can show, built for a whole
    /// screen of `size` without the zones (a clock, countdown or ticker would be stale while
    /// the box plays them), with its duration in seconds. Videos are left out (loops on the
    /// box are a later step). `None`: no such channel.
    pub fn stills(
        &self,
        id: &str,
        data: &ShowData,
        size: Size,
        now: chrono::NaiveDateTime,
    ) -> Option<Vec<(Slide, Size, f64)>> {
        let (store, cache) = (&self.stored, &self.cache);
        let ch = store.channels.iter().find(|c| c.id == id)?;
        let picked = schedule::pick(&ch.slots, ch.default_playlist.as_deref(), now);
        let Some(pl) = picked.and_then(|(p, _)| store.playlists.iter().find(|x| x.id == p)) else {
            return Some(Vec::new());
        };
        let zone = model::Rect::new(0.0, 0.0, size.width, size.height);
        let wx = wx(cache, &store.settings, now_ms());
        let mut out = Vec::new();
        for it in &pl.items {
            let feed = match &it.content {
                SignageContent::Video { .. } => continue,
                SignageContent::Feed { feed, .. } => {
                    store.feeds.iter().find(|f| &f.id == feed).map(|f| {
                        let mut f = f.clone();
                        let rows = cache.feeds.get(&f.id).map(|c| {
                            f.columns = c.columns.clone();
                            c.rows.clone()
                        });
                        (f, rows.unwrap_or_default())
                    })
                }
                _ => None,
            };
            if let Ok((mut slide, canvas)) =
                compose::item(&it.content, data, feed.as_ref(), wx.as_ref(), zone, size)
            {
                if !matches!(it.content, SignageContent::Slide { .. }) {
                    compose::stamp(&mut slide, &format!("{id}:{}:still", it.id));
                }
                out.push((slide, canvas, it.duration.clamp(1.0, 3600.0)));
            }
        }
        Some(out)
    }
}

impl Playing {
    /// What a signage screen draws (the render thread; see the module docs).
    pub fn plan(&self, channel: &str) -> ScreenPlan<'static> {
        let mut plan = ScreenPlan::default();
        let Some(f) = lock(&self.frames).get(channel).cloned() else {
            plan.blank = true;
            plan.fingerprint = 3;
            return plan;
        };
        if let Some((slide, canvas)) = &f.main {
            plan.slides.push(PlannedSlide {
                slide: Cow::Owned(slide.clone()),
                canvas: *canvas,
                layer: Layer::Slide,
            });
        }
        plan.message = Some(PlannedSlide {
            slide: Cow::Owned(f.chrome.clone()),
            canvas: f.size,
            layer: Layer::Messages,
        });
        plan.changes = Some(HashMap::from([(Layer::Slide, f.change.clone())]));
        plan.fingerprint = f.fingerprint;
        plan
    }

    /// One look at every channel (see the module docs). True when a screen must be drawn
    /// again.
    pub fn tick(
        &self,
        p: &Programme,
        data: &ShowData,
        local: chrono::DateTime<chrono::Local>,
        at: Instant,
    ) -> bool {
        let ms = now_ms();
        let now = local.naive_local();
        let (store, cache) = (&p.stored, &p.cache);
        let feed_rows = |id: &str| -> Option<(SignageFeed, Vec<Row>)> {
            let f = store.feeds.iter().find(|f| f.id == id)?.clone();
            let mut f = f;
            let rows = cache.feeds.get(id).map(|c| {
                f.columns = c.columns.clone();
                f.problem = c.problem.clone();
                c.rows.clone()
            });
            Some((f, rows.unwrap_or_default()))
        };
        let weather = fresh_weather(cache, &store.settings, ms);
        let unit = unit(&store.settings);
        let wx = wx(cache, &store.settings, ms);
        let clock = (
            format!("{:02}:{:02}", now.hour(), now.minute()),
            format!("{} {} {}", now.format("%A"), now.day(), now.format("%B")),
        );
        let countdown = schedule::next_service(&store.settings.services, now).map(|(t, s)| {
            let secs = schedule::seconds_until(&local, t);
            let name = if s.name.is_empty() {
                "Next service".to_string()
            } else {
                s.name.clone()
            };
            (name, schedule::countdown(secs))
        });
        let mut dirty = false;
        let mut players = lock(&self.players);
        players.retain(|id, _| store.channels.iter().any(|c| &c.id == id));
        let mut nows = HashMap::new();
        let mut frames = HashMap::new();
        let mut sounds = crate::element_video::SignageSounds::default();
        for ch in &store.channels {
            let size = data
                .screens
                .iter()
                .find(|s| matches!(&s.kind, ScreenKind::Signage { channel } if *channel == ch.id))
                .map_or(Size::HD, |s| s.size);
            let zones = compose::zones(ch.layout, size);
            let picked = schedule::pick(&ch.slots, ch.default_playlist.as_deref(), now);
            let playlist = picked.and_then(|(p, _)| store.playlists.iter().find(|x| x.id == p));
            let p = players.entry(ch.id.clone()).or_insert_with(|| Player {
                playlist: None,
                index: 0,
                item: None,
                started: at,
                change: LayerChange {
                    seq: 0,
                    transition: Transition::CUT,
                    at,
                },
                logged: HashSet::new(),
                problem: None,
            });
            let pid = playlist.map(|p| p.id.clone());
            let mut advance = false;
            if p.playlist != pid {
                p.playlist = pid;
                p.index = 0;
                p.item = None;
                advance = true;
            } else if let Some(pl) = playlist {
                let cur = pl.items.iter().position(|i| Some(&i.id) == p.item.as_ref());
                match cur {
                    Some(i) => {
                        p.index = i;
                        let d = Duration::from_secs_f64(pl.items[i].duration.clamp(1.0, 3600.0));
                        if at.duration_since(p.started) >= d {
                            p.index = i + 1;
                            advance = true;
                        }
                    }
                    // The item was removed (or nothing showed yet): the next one.
                    None => advance = true,
                }
            }
            let mut main: Option<(Slide, Size)> = None;
            let mut shown: Option<&SignageItem> = None;
            if let Some(pl) = playlist.filter(|pl| !pl.items.is_empty()) {
                let n = pl.items.len();
                let start = p.index % n;
                if advance && start == 0 {
                    // A new round: problems are looked for afresh.
                    p.problem = None;
                }
                for k in 0..n {
                    let i = (start + k) % n;
                    let it = &pl.items[i];
                    let feed = match &it.content {
                        SignageContent::Feed { feed, .. } => feed_rows(feed),
                        _ => None,
                    };
                    match compose::item(
                        &it.content,
                        data,
                        feed.as_ref(),
                        wx.as_ref(),
                        zones.main,
                        size,
                    ) {
                        Ok(mut m) => {
                            // A presentation's slide keeps its own IDs; built ones get stable
                            // ones (H02-1).
                            if !matches!(it.content, SignageContent::Slide { .. }) {
                                compose::stamp(&mut m.0, &format!("{}:{}", ch.id, it.id));
                            }
                            let other = p.item.as_deref() != Some(it.id.as_str());
                            if other || advance {
                                p.index = i;
                                p.item = Some(it.id.clone());
                                p.started = at;
                            }
                            if other {
                                p.change = LayerChange {
                                    seq: self.seq.fetch_add(1, Ordering::Relaxed) + 1,
                                    transition: it
                                        .transition
                                        .clone()
                                        .unwrap_or_else(|| Transition::dissolve(1.0)),
                                    at,
                                };
                            }
                            main = Some(m);
                            shown = Some(it);
                            break;
                        }
                        Err(why) => {
                            if p.logged.insert(format!("{}:{why}", it.id)) {
                                tracing::warn!(channel = %ch.name, "signage: skipped an item: {why}");
                            }
                            if p.logged.len() > 200 {
                                p.logged.clear();
                            }
                            p.problem = Some(why);
                        }
                    }
                }
            }
            if shown.is_none() {
                p.item = None;
            }
            let over = store
                .over
                .as_ref()
                .filter(|o| o.until.is_none_or(|u| ms < u))
                .filter(|o| o.channels.is_empty() || o.channels.contains(&ch.id));
            let fade = crate::element_video::signage_fade(&p.change.transition);
            sounds.fades.insert(ch.id.clone(), fade);
            // A video item with its sound switched on plays it (see `sync_signage_plays`),
            // muted while an override covers the channel (its picture is hidden then).
            if let (Some(SignageContent::Video { sound: true, .. }), Some((slide, _))) =
                (shown.map(|i| &i.content), &main)
            {
                sounds.plays.extend(
                    crate::element_video::video_elements(slide, &data.content.assets)
                        .into_iter()
                        .map(|video| crate::element_video::SignageSound {
                            slide: slide.id,
                            video,
                            since: p.change.at,
                            fade,
                            channel: ch.id.clone(),
                            heard: over.is_none(),
                        }),
                );
            }
            let mut ticker = ch.ticker.trim().to_string();
            if let Some((_, rows)) = ch.ticker_feed.as_deref().and_then(feed_rows) {
                let f = store
                    .feeds
                    .iter()
                    .find(|f| Some(&f.id) == ch.ticker_feed.as_ref());
                let cols = cache
                    .feeds
                    .get(ch.ticker_feed.as_deref().unwrap_or_default())
                    .map(|c| c.columns.clone())
                    .unwrap_or_default();
                for r in rows.iter().take(20) {
                    let m = f.map(|f| f.mapping.clone()).unwrap_or_default();
                    let (when, title, _) = feeds::mapped(r, &m, &cols);
                    let t = if when.is_empty() {
                        title
                    } else {
                        format!("{when} · {title}")
                    };
                    if !t.is_empty() {
                        if !ticker.is_empty() {
                            ticker.push_str("   •   ");
                        }
                        ticker.push_str(&t);
                    }
                }
            }
            let mut chrome = compose::chrome(
                &compose::Chrome {
                    layout: ch.layout,
                    clock: clock.clone(),
                    countdown: countdown.clone(),
                    weather: weather.map(|w| (w, unit)),
                    ticker,
                    over,
                },
                size,
            );
            compose::stamp(&mut chrome, &format!("{}:zones", ch.id));
            let mut h = std::collections::hash_map::DefaultHasher::new();
            serde_json::to_vec(&main).unwrap_or_default().hash(&mut h);
            serde_json::to_vec(&chrome).unwrap_or_default().hash(&mut h);
            size.width.to_bits().hash(&mut h);
            size.height.to_bits().hash(&mut h);
            p.change.seq.hash(&mut h);
            let fingerprint = h.finish();
            let next = playlist.and_then(|pl| {
                let n = pl.items.len();
                (n > 1).then(|| title(&pl.items[(p.index + 1) % n], data, store))
            });
            nows.insert(
                ch.id.clone(),
                SignageNow {
                    playlist: playlist.map(|p| p.id.clone()),
                    slot: picked.and_then(|(_, s)| s.map(str::to_string)),
                    item: shown.map(|i| title(i, data, store)),
                    next,
                    health: match (shown, &p.problem) {
                        (None, None) => SignageHealth::Idle,
                        (Some(_), None) => SignageHealth::Ok,
                        _ => SignageHealth::Problem,
                    },
                    problem: p.problem.clone(),
                    overridden: over.is_some(),
                },
            );
            frames.insert(
                ch.id.clone(),
                Frame {
                    main,
                    size,
                    chrome,
                    change: p.change.clone(),
                    fingerprint,
                },
            );
        }
        drop(players);
        *lock(&self.nows) = nows;
        *lock(&self.sounds) = sounds;
        let mut current = lock(&self.frames);
        for (id, f) in frames {
            let same = current
                .get(&id)
                .is_some_and(|o| o.fingerprint == f.fingerprint);
            if !same {
                current.insert(id, Arc::new(f));
                dirty = true;
            }
        }
        let n = current.len();
        current.retain(|id, _| store.channels.iter().any(|c| &c.id == id));
        dirty |= current.len() != n;
        dirty
    }

    /// Stops drawing the channels (this server is no longer the site's server): true when a
    /// screen must be drawn again (blank).
    pub fn stand_down(&self) -> bool {
        lock(&self.players).clear();
        lock(&self.nows).clear();
        *lock(&self.sounds) = Default::default();
        let mut frames = lock(&self.frames);
        let had = !frames.is_empty();
        frames.clear();
        had
    }
}

/// The settings' unit sign.
pub fn unit(s: &SignageSettings) -> &'static str {
    if s.fahrenheit { "°F" } else { "°C" }
}

/// The weather slides show now (`None`: off, no place, nothing fresh).
pub fn wx<'a>(c: &'a Cache, s: &'a SignageSettings, ms: u64) -> Option<tokens::Wx<'a>> {
    Some(tokens::Wx {
        weather: fresh_weather(c, s, ms)?,
        place: s.place.as_ref().map_or("", |p| p.name.as_str()),
        unit: unit(s),
    })
}

/// The forecast when a place is set and it isn't stale.
pub fn fresh_weather<'a>(
    c: &'a Cache,
    s: &SignageSettings,
    ms: u64,
) -> Option<&'a protocol::SignageWeather> {
    s.place.as_ref()?;
    if !s.weather {
        return None;
    }
    c.weather
        .as_ref()
        .filter(|w| ms.saturating_sub(w.read_at) <= weather::STALE.as_millis() as u64)
}

/// An item's title for now/next.
pub fn title(it: &SignageItem, data: &ShowData, s: &Stored) -> String {
    match &it.content {
        SignageContent::Slide {
            presentation,
            slide,
        } => presentation
            .parse::<uuid::Uuid>()
            .ok()
            .and_then(|u| data.content.presentation(model::PresentationId(u)))
            .map_or_else(
                || "A missing presentation".into(),
                |p| format!("{} · slide {}", p.name, slide + 1),
            ),
        SignageContent::Image { asset } | SignageContent::Video { asset, .. } => asset
            .parse::<uuid::Uuid>()
            .map(|u| data.content.asset_name(model::MediaAssetId(u)))
            .unwrap_or_else(|_| "A missing media file".into()),
        SignageContent::Text { title, .. } => title.clone(),
        SignageContent::Feed { feed, .. } => s
            .feeds
            .iter()
            .find(|f| &f.id == feed)
            .map_or_else(|| "A deleted feed".into(), |f| format!("Feed: {}", f.name)),
        SignageContent::Weather => "Weather".into(),
    }
}
