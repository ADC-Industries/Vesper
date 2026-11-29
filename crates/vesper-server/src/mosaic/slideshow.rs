//! Display boxes' fallback slideshows (`docs/MOSAIC-DISPLAY-PLAN.md` §5, owner decision 3:
//! rendered channels plus a pushed fallback slideshow, no signage player on the box).
//!
//! For every screen of a Vesper Mosaic Display box that can keep one (capability `slideshow`)
//! whose feed shows a signage channel of this server (the screen's source, or its Mosaic
//! channel's, is the signage channel's output), this server renders the channel's current
//! playlist as stills ([`crate::signage::Signage::stills`]: each item for a whole screen, no
//! zones) at the screen's size (turned for a screen turned 90° or 270°), through the render
//! thread's export frames, and puts them on the box (`PUT slideshow/stills/{sha256}`, only
//! those it hasn't got, then `POST slideshow` with the order and durations). The box plays
//! them when the feed is lost beyond its hold, before the logo and black.
//!
//! - **Only what changed**: the stills are rendered again only when the composed slides
//!   change (another playlist from the schedule, an edited item or feed), and the set's hash
//!   (over the stills and their durations) is compared with the one the box reports: the same
//!   set is never sent twice.
//! - **Per screen on or off** (`PUT /mosaic/boxes/{machine}/screens/{n}/slideshow`, on unless
//!   switched off): a screen switched off, or whose feed no longer shows signage, has its
//!   slideshow taken off the box. A wall's tiles get none (a tile would show the whole still).
//!   A screen unplugged, switched off at the wall or not running keeps the set it has (it is
//!   what the box shows if the feed is lost when the display comes back).
//!   The box draws a small "offline" mark over the stills unless the admin switched it off
//!   (`mark`, per screen): the switch goes with the set (`BoxSlideshow::no_mark`), and a set
//!   whose mark differs is sent again (its stills are on the box already).
//! - **Little kept in memory**: the stills' PNGs are kept only until every box that wants
//!   them has them (or while a push is tried again); then only their hashes are. A box that
//!   later misses a still (a new box, its stills lost) has the set rendered again.
//! - Runs every Mosaic poll on the site's server (it renders the signage); a failure is
//!   tried again after [`RETRY`] and shown on the screen (`MosaicSlideshow.problem`).

use super::*;
use protocol::mosaic_box::{BoxSlide, BoxSlideshow, BoxSlideshows};
use protocol::{MosaicSlideshow, SignageChannel};
use serde_json::Value;
use sha2::Digest;

/// A failed render or push is tried again after this.
pub const RETRY: Duration = Duration::from_secs(60);
/// The largest still rendered (the render thread's export frames).
const MAX_SIDE: u32 = 3840;

/// A SHA-256 as lowercase hex.
fn sha256_hex(bytes: &[u8]) -> String {
    sha2::Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// A screen that should have a slideshow.
#[derive(Clone, Debug, PartialEq)]
pub struct Want {
    /// The box (its fingerprint).
    pub machine: String,
    /// The screen's number.
    pub screen: u32,
    /// The signage channel (its id).
    pub channel: String,
    /// The stills' size, px (the screen's mode, turned with the screen).
    pub size: (u32, u32),
    /// The box draws the "offline" mark over the stills.
    pub mark: bool,
}

/// A channel's stills as rendered for one size.
#[derive(Clone)]
struct Rendered {
    /// What they were rendered from.
    key: u64,
    /// The set's hash.
    hash: String,
    /// The stills: SHA-256, duration (ms).
    stills: Vec<(String, u32)>,
    /// Their PNGs by SHA-256, only while a box may still need them ([`Pushes::release`]).
    pngs: HashMap<String, Arc<Vec<u8>>>,
}

impl Rendered {
    /// Every still's PNG is here.
    fn has_pngs(&self) -> bool {
        self.stills
            .iter()
            .all(|(sha, _)| self.pngs.contains_key(sha))
    }
}

impl Pushes {
    /// Drops the PNGs of the sets no screen still waits for (one whose push failed is tried
    /// again with them): only their hashes stay in memory.
    fn release(&mut self, wants: &[Want]) {
        let problems = &self.problems;
        for ((ch, w, h), r) in self.rendered.iter_mut() {
            let retrying = wants.iter().any(|x| {
                &x.channel == ch
                    && x.size == (*w, *h)
                    && problems.contains_key(&(x.machine.clone(), x.screen))
            });
            if !retrying {
                r.pngs.clear();
            }
        }
    }
}

/// The screens [`Mosaic::slideshow_wants`] found.
#[derive(Debug, Default)]
pub struct Wanted {
    /// The screens that should have a slideshow (their size known).
    pub wants: Vec<Want>,
    /// Screens that would, but are unplugged or not running (no size): their set on the box,
    /// if any, is left alone (it is for when the feed is lost, so it stays for when the
    /// display comes back).
    pub keep: Vec<(String, u32)>,
    /// The signage channel's name each screen's feed shows, by (box, screen).
    pub names: HashMap<(String, u32), String>,
}

/// What the slideshows' upkeep knows ([`Mosaic`]'s, behind its own lock).
#[derive(Default)]
pub struct Pushes {
    /// Rendered stills by (channel, width, height).
    rendered: HashMap<(String, u32, u32), Rendered>,
    /// What each box said it has (`GET slideshow`), by fingerprint.
    boxes: HashMap<String, BoxSlideshows>,
    /// The signage channel's name each screen's feed shows, by (box, screen).
    channels: HashMap<(String, u32), String>,
    /// The last failure per screen and when (tried again after [`RETRY`]).
    problems: HashMap<(String, u32), (String, Instant)>,
}

/// The set's hash over its stills and their durations.
pub fn set_hash(items: &[BoxSlide]) -> String {
    let mut text = String::from("vesper-slideshow/1\n");
    for i in items {
        text.push_str(&format!("{} {}\n", i.sha256, i.duration_ms));
    }
    sha256_hex(text.as_bytes())
}

/// The stills' size for a screen whose mode is `w`×`h`, turned `rotation` degrees.
pub fn still_size(w: u32, h: u32, rotation: u16) -> (u32, u32) {
    let (w, h) = if matches!(rotation % 360, 90 | 270) {
        (h, w)
    } else {
        (w, h)
    };
    // The longest side at most MAX_SIDE, the aspect kept.
    let k = (MAX_SIDE as f64 / w.max(h).max(1) as f64).min(1.0);
    (
        ((w as f64 * k).round() as u32).max(1),
        ((h as f64 * k).round() as u32).max(1),
    )
}

impl Mosaic {
    /// `PUT /mosaic/boxes/{machine}/screens/{n}/slideshow` (blocking): a screen's fallback
    /// slideshow on or off (off: taken off the box at the next round), and its "offline" mark
    /// (`None`: as it was).
    pub fn set_slideshow(
        &self,
        machine: &str,
        n: u32,
        on: bool,
        mark: Option<bool>,
    ) -> Result<(), ApiError> {
        self.managed_box(machine)?;
        self.check_screen(machine, n)?;
        let mut s = lock(&self.store);
        let screen = s.screen_mut(machine, n);
        screen.slideshow_off = !on;
        if let Some(m) = mark {
            screen.slideshow_no_mark = !m;
        }
        self.save(&s)?;
        drop(s);
        lock(&self.slideshows)
            .problems
            .remove(&(machine.to_string(), n));
        self.kick.notify_one();
        Ok(())
    }

    /// A screen's slideshow for `GET /mosaic` (a Vesper box's screens only).
    pub(super) fn slideshow_of(
        &self,
        c: &Candidate,
        n: u32,
        off: bool,
        no_mark: bool,
    ) -> Option<MosaicSlideshow> {
        let fp = &c.device.fingerprint;
        let supported = lock(&self.live).get(fp).is_some_and(|l| {
            l.info.as_ref().is_some_and(|i| {
                i.capabilities
                    .contains(&mosaic_box::BoxCapability::Slideshow)
            })
        });
        let p = lock(&self.slideshows);
        let key = (fp.clone(), n);
        let on_box = p
            .boxes
            .get(fp)
            .and_then(|b| b.slideshows.iter().find(|s| s.screen == n));
        Some(MosaicSlideshow {
            on: !off,
            mark: !no_mark,
            channel: p.channels.get(&key).cloned(),
            supported,
            images: on_box.map_or(0, |s| s.images),
            bytes: on_box.map_or(0, |s| s.bytes),
            pushed_at: on_box.map(|s| s.pushed_at),
            playing: on_box.is_some_and(|s| s.playing),
            problem: p.problems.get(&key).map(|(e, _)| e.clone()),
        })
    }

    /// The Vesper boxes that keep slideshows and are online: fingerprint and name.
    fn slideshow_boxes(&self) -> Vec<(String, String)> {
        let live = lock(&self.live);
        lock(&self.candidates)
            .iter()
            .filter(|c| {
                matches!(
                    c.device.health,
                    DeviceHealth::Online | DeviceHealth::NeedsAttention
                ) && live.get(&c.device.fingerprint).is_some_and(|l| {
                    l.reachable
                        && l.info.as_ref().is_some_and(|i| {
                            i.capabilities
                                .contains(&mosaic_box::BoxCapability::Slideshow)
                        })
                })
            })
            .map(|c| (c.device.fingerprint.clone(), c.device.name.clone()))
            .collect()
    }

    /// The screens of `boxes` that should have a slideshow: each screen switched on, not a
    /// wall's tile, whose feed shows one of `channels` (signage channels, by their output's
    /// source); those unplugged or not running (no size) are kept as they are
    /// ([`Wanted::keep`]).
    pub fn slideshow_wants(&self, boxes: &[String], channels: &[SignageChannel]) -> Wanted {
        let store = lock(&self.store);
        let live = lock(&self.live);
        let mut out = Wanted::default();
        for fp in boxes {
            let Some(l) = live.get(fp) else { continue };
            let Some(b) = store.boxes.get(fp) else {
                continue;
            };
            for sc in &l.screens {
                let Some(stored) = b.screens.get(&sc.number) else {
                    continue;
                };
                let source = match &stored.feed {
                    Some(MosaicFeed::Source { source }) => source.clone(),
                    Some(MosaicFeed::Channel { channel }) => {
                        match store.channels.iter().find(|c| &c.id == channel) {
                            Some(c) => c.source.clone(),
                            None => continue,
                        }
                    }
                    _ => continue,
                };
                let Some(ch) = channels
                    .iter()
                    .find(|c| !c.source.is_empty() && c.source == source)
                else {
                    continue;
                };
                out.names.insert((fp.clone(), sc.number), ch.name.clone());
                if stored.slideshow_off || store.wall_of(fp, sc.number).is_some() {
                    continue;
                }
                // Unplugged, switched off at the wall, not (yet) running: no size to render
                // at, but the set it has stays for when the display is back.
                let (Some(w), Some(h)) = (sc.width, sc.height) else {
                    out.keep.push((fp.clone(), sc.number));
                    continue;
                };
                if sc.connected == Some(false) {
                    out.keep.push((fp.clone(), sc.number));
                    continue;
                }
                let rotation = sc
                    .settings
                    .as_ref()
                    .and_then(|s| s.get("rotation"))
                    .and_then(Value::as_u64)
                    .unwrap_or(0) as u16;
                out.wants.push(Want {
                    machine: fp.clone(),
                    screen: sc.number,
                    channel: ch.id.clone(),
                    size: still_size(w, h, rotation),
                    mark: !stored.slideshow_no_mark,
                });
            }
        }
        out
    }

    /// Notes a screen's failure (logged when it is new).
    fn slideshow_failed(&self, machine: &str, n: u32, why: String) {
        let mut p = lock(&self.slideshows);
        let key = (machine.to_string(), n);
        if p.problems.get(&key).is_none_or(|(e, _)| *e != why) {
            tracing::warn!("mosaic: screen {n}'s fallback slideshow on {machine}: {why}");
        }
        p.problems.insert(key, (why, Instant::now()));
    }

    /// A screen failed less than [`RETRY`] ago.
    fn slideshow_waiting(&self, machine: &str, n: u32) -> bool {
        lock(&self.slideshows)
            .problems
            .get(&(machine.to_string(), n))
            .is_some_and(|(_, t)| t.elapsed() < RETRY)
    }
}

/// Renders a channel's stills at `size` (through the render thread), or the ones rendered
/// before when the slides are the same (`pngs`: and their PNGs are still here, else they are
/// rendered again).
async fn render(
    shared: &Arc<Shared>,
    channel: &str,
    size: (u32, u32),
    pngs: bool,
) -> Result<Rendered, String> {
    let data = shared.data();
    let now = chrono::Local::now().naive_local();
    let slides = shared
        .signage
        .stills(
            channel,
            &data,
            model::Size::new(size.0 as f64, size.1 as f64),
            now,
        )
        .ok_or("the signage channel is gone")?;
    drop(data);
    let key = {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        serde_json::to_vec(&slides).unwrap_or_default().hash(&mut h);
        size.hash(&mut h);
        h.finish()
    };
    let cache_key = (channel.to_string(), size.0, size.1);
    if let Some(r) = lock(&shared.mosaic.slideshows).rendered.get(&cache_key)
        && r.key == key
        && (!pngs || r.has_pngs())
    {
        return Ok(r.clone());
    }
    let mut stills = Vec::new();
    let mut by_sha = HashMap::new();
    for (slide, canvas, secs) in slides {
        let (reply, rx) = tokio::sync::oneshot::channel();
        let job = crate::engine::ThumbJob {
            slide,
            canvas,
            background: None,
            width: size.0,
            height: size.1,
            interactive: false,
            transparent: false,
            export: true,
            reply,
        };
        if !shared.send_render(crate::engine::Cmd::Thumbnail(Box::new(job))) {
            return Err("the renderer is not running".into());
        }
        let frame = rx
            .await
            .map_err(|_| "the renderer stopped".to_string())?
            .map_err(|e| format!("rendering a still: {e:#}"))?;
        let png = tokio::task::spawn_blocking(move || crate::thumbs::encode_png(&frame))
            .await
            .map_err(|e| e.to_string())?
            .map_err(|e| format!("{e:#}"))?;
        let ms = (secs * 1000.0).round().clamp(1000.0, 3_600_000.0) as u32;
        let sha = sha256_hex(&png);
        by_sha.insert(sha.clone(), Arc::new(png));
        stills.push((sha, ms));
    }
    let items: Vec<BoxSlide> = stills
        .iter()
        .map(|(sha, ms)| BoxSlide {
            sha256: sha.clone(),
            duration_ms: *ms,
        })
        .collect();
    let r = Rendered {
        key,
        hash: set_hash(&items),
        stills,
        pngs: by_sha,
    };
    let mut p = lock(&shared.mosaic.slideshows);
    // Only the sizes and channels still wanted are kept (pruned by the round).
    p.rendered.insert(cache_key, r.clone());
    Ok(r)
}

/// Runs `f` with box `fp`'s client (blocking).
fn on_vesper<T>(
    mosaic: &Mosaic,
    site: &Site,
    fp: &str,
    f: impl FnOnce(&client::VesperClient<'_>) -> Result<T, String>,
) -> Result<T, String> {
    let t = mosaic.target(site, fp)?;
    f(&t.client())
}

/// One round: every slideshow box's sets as they should be ([module docs](self)).
pub async fn round(shared: &Arc<Shared>) {
    if !shared.mosaic.managed() || !shared.signage.managed() {
        return;
    }
    let boxes = shared.mosaic.slideshow_boxes();
    if boxes.is_empty() {
        let mut p = lock(&shared.mosaic.slideshows);
        p.boxes.clear();
        p.channels.clear();
        p.rendered.clear();
        return;
    }
    let channels = shared.signage.state().channels;
    let fps: Vec<String> = boxes.iter().map(|(fp, _)| fp.clone()).collect();
    let Wanted { wants, keep, names } = shared.mosaic.slideshow_wants(&fps, &channels);
    {
        let mut p = lock(&shared.mosaic.slideshows);
        p.channels = names;
        p.boxes.retain(|fp, _| fps.contains(fp));
        p.problems
            .retain(|(fp, n), _| wants.iter().any(|w| &w.machine == fp && w.screen == *n));
        p.rendered
            .retain(|(ch, w, h), _| wants.iter().any(|x| &x.channel == ch && x.size == (*w, *h)));
    }
    for (fp, _name) in &boxes {
        // What the box has.
        let (sh, f) = (shared.clone(), fp.clone());
        let has = tokio::task::spawn_blocking(move || {
            on_vesper(&sh.mosaic, &sh.site, &f, |c| c.slideshows())
        })
        .await
        .unwrap_or_else(|e| Err(e.to_string()));
        let mut has = match has {
            Ok(h) => h,
            Err(e) => {
                tracing::debug!("mosaic: slideshows of {fp}: {e}");
                continue;
            }
        };
        // Screens that should have none (not those unplugged or not running: kept).
        for s in has.slideshows.clone() {
            if wants
                .iter()
                .any(|w| &w.machine == fp && w.screen == s.screen)
                || keep.iter().any(|(m, n)| m == fp && *n == s.screen)
            {
                continue;
            }
            let (sh, f) = (shared.clone(), fp.clone());
            let r = tokio::task::spawn_blocking(move || {
                on_vesper(&sh.mosaic, &sh.site, &f, |c| {
                    c.set_slideshow(&BoxSlideshow {
                        screen: s.screen,
                        ..Default::default()
                    })
                })
            })
            .await
            .unwrap_or_else(|e| Err(e.to_string()));
            match r {
                Ok(()) => has.slideshows.retain(|x| x.screen != s.screen),
                Err(e) => {
                    tracing::warn!("mosaic: screen {}'s slideshow on {fp} stays: {e}", s.screen)
                }
            }
        }
        for w in wants.iter().filter(|w| &w.machine == fp) {
            if shared.mosaic.slideshow_waiting(fp, w.screen) {
                continue;
            }
            let rendered = match render(shared, &w.channel, w.size, false).await {
                Ok(r) => r,
                Err(e) => {
                    shared.mosaic.slideshow_failed(fp, w.screen, e);
                    continue;
                }
            };
            let current = has.slideshows.iter().find(|s| s.screen == w.screen);
            let same = if rendered.stills.is_empty() {
                current.is_none()
            } else {
                current.is_some_and(|s| s.hash == rendered.hash && s.no_mark == !w.mark)
            };
            if same {
                lock(&shared.mosaic.slideshows)
                    .problems
                    .remove(&(fp.clone(), w.screen));
                continue;
            }
            // The box misses stills whose PNGs were let go: rendered again.
            let lacks = |r: &Rendered| {
                r.stills
                    .iter()
                    .any(|(sha, _)| !has.stills.contains(sha) && !r.pngs.contains_key(sha))
            };
            let rendered = if lacks(&rendered) {
                match render(shared, &w.channel, w.size, true).await {
                    Ok(r) => r,
                    Err(e) => {
                        shared.mosaic.slideshow_failed(fp, w.screen, e);
                        continue;
                    }
                }
            } else {
                rendered
            };
            let show = BoxSlideshow {
                screen: w.screen,
                hash: if rendered.stills.is_empty() {
                    String::new()
                } else {
                    rendered.hash.clone()
                },
                items: rendered
                    .stills
                    .iter()
                    .map(|(sha, ms)| BoxSlide {
                        sha256: sha.clone(),
                        duration_ms: *ms,
                    })
                    .collect(),
                no_mark: !w.mark,
            };
            let missing: Vec<(String, Arc<Vec<u8>>)> = {
                let mut seen = std::collections::HashSet::new();
                rendered
                    .stills
                    .iter()
                    .filter(|(sha, _)| !has.stills.contains(sha) && seen.insert(sha.clone()))
                    .filter_map(|(sha, _)| Some((sha.clone(), rendered.pngs.get(sha)?.clone())))
                    .collect()
            };
            let (sh, f) = (shared.clone(), fp.clone());
            let r = tokio::task::spawn_blocking(move || {
                on_vesper(&sh.mosaic, &sh.site, &f, |c| {
                    for (sha, png) in &missing {
                        c.put_still(sha, png)?;
                    }
                    c.set_slideshow(&show)?;
                    c.slideshows()
                })
            })
            .await
            .unwrap_or_else(|e| Err(e.to_string()));
            match r {
                Ok(now) => {
                    tracing::info!(
                        "mosaic: screen {}'s fallback slideshow put on {fp} ({} stills)",
                        w.screen,
                        rendered.stills.len()
                    );
                    lock(&shared.mosaic.slideshows)
                        .problems
                        .remove(&(fp.clone(), w.screen));
                    has = now;
                }
                Err(e) => {
                    shared
                        .mosaic
                        .slideshow_failed(fp, w.screen, format!("not put on the box: {e}"))
                }
            }
        }
        lock(&shared.mosaic.slideshows)
            .boxes
            .insert(fp.clone(), has);
    }
    lock(&shared.mosaic.slideshows).release(&wants);
}

/// Keeps the boxes' slideshows every Mosaic poll (and when kicked) until the server stops.
pub fn start(shared: &Arc<Shared>, mut stop: tokio::sync::watch::Receiver<bool>) {
    let sh = shared.clone();
    tokio::spawn(async move {
        loop {
            round(&sh).await;
            tokio::select! {
                _ = tokio::time::sleep(sh.mosaic.poll) => {}
                _ = stop.wait_for(|s| *s) => break,
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stills_turn_with_the_screen_and_stay_in_size() {
        assert_eq!(still_size(1920, 1080, 0), (1920, 1080));
        assert_eq!(still_size(1920, 1080, 90), (1080, 1920));
        assert_eq!(still_size(1920, 1080, 180), (1920, 1080));
        assert_eq!(still_size(7680, 4320, 0), (3840, 2160), "at most 3840 px");
    }

    /// R11 B2-2: once the boxes have a set, only its hashes stay in memory; a set whose push
    /// is tried again keeps its PNGs.
    #[test]
    fn rendered_pngs_are_let_go_once_no_screen_waits() {
        let want = |machine: &str, channel: &str| Want {
            machine: machine.into(),
            screen: 1,
            channel: channel.into(),
            size: (1920, 1080),
            mark: true,
        };
        let set = |sha: &str| Rendered {
            key: 1,
            hash: "h".into(),
            stills: vec![(sha.into(), 5000)],
            pngs: HashMap::from([(sha.to_string(), Arc::new(vec![1u8; 16]))]),
        };
        let mut p = Pushes::default();
        p.rendered.insert(("lobby".into(), 1920, 1080), set("aa"));
        p.rendered.insert(("hall".into(), 1920, 1080), set("bb"));
        p.problems.insert(
            ("box-b".into(), 1),
            ("not put on the box".into(), Instant::now()),
        );
        let wants = [want("box-a", "lobby"), want("box-b", "hall")];
        p.release(&wants);
        let lobby = &p.rendered[&("lobby".to_string(), 1920, 1080)];
        assert!(lobby.pngs.is_empty() && !lobby.has_pngs());
        assert_eq!(lobby.stills.len(), 1, "the hashes stay");
        let hall = &p.rendered[&("hall".to_string(), 1920, 1080)];
        assert!(hall.has_pngs(), "tried again: kept");
    }

    #[test]
    fn a_sets_hash_follows_its_stills_and_durations() {
        let s = |sha: &str, ms| BoxSlide {
            sha256: sha.into(),
            duration_ms: ms,
        };
        let a = set_hash(&[s("aa", 5000), s("bb", 5000)]);
        assert_eq!(a, set_hash(&[s("aa", 5000), s("bb", 5000)]));
        assert_ne!(a, set_hash(&[s("bb", 5000), s("aa", 5000)]), "the order");
        assert_ne!(a, set_hash(&[s("aa", 6000), s("bb", 5000)]), "a duration");
        assert_eq!(a.len(), 64);
    }
}
