//! What the display program keeps for its next run, should it crash: with it the screens and
//! the sound come back as they were, before control has said a word.
//!
//! Two files in the starter's folder, which goes with the starter (a server started anew shows
//! nothing, as ever):
//!
//! - [`SHOW`]: what control sent, as it was sent ([`ToDisplay`] lines): fonts, discovery
//!   server, the documents, the state, the signage. Written at once when the first change
//!   comes, then at most every [`EVERY`].
//! - [`NOW`]: what goes on by itself: where each play is, the recording and the streams, and
//!   the [`Guard`]. Written when it changes, and every [`ALIVE`] as a sign of life.
//!
//! The next run ([`read`]) takes them as if control had sent them. A video goes on where it
//! would be by now, as the clock is the machine's.
//!
//! **A show that kills the display** must not do so for ever ([`Guard`]). A run that ends
//! within [`EARLY`] of putting something new on is counted; after the second in a row the
//! videos and sounds of that state are left out, after the third everything but the screens'
//! backgrounds, until something else is shown.

use crate::bundle::{Bundle, Doc, DocRef};
use crate::show::ShowState;
use crate::signage::Programme;
use crate::wire::{PlayNow, Show, ToDisplay};
use model::{AudioDeviceConfig, DocumentKind, ScreenId};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

/// What control sent.
pub const SHOW: &str = "display-show.jsonl";
/// What goes on by itself.
pub const NOW: &str = "display-now.json";

/// The files are written at most this often.
const EVERY: Duration = Duration::from_millis(250);
/// The sign of life.
const ALIVE: Duration = Duration::from_secs(1);
/// A run that ends within this of putting something new on may have died of it.
const EARLY: Duration = Duration::from_secs(10);

/// What it recorded and streamed.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Captures {
    /// The recorded screen.
    pub recording: Option<ScreenId>,
    /// Stream targets, and the screen each gets.
    pub streams: Vec<(String, ScreenId)>,
}

impl Captures {
    /// There are any.
    pub fn any(&self) -> bool {
        self.recording.is_some() || !self.streams.is_empty()
    }
}

/// Keeps a show that kills the display from doing so for ever (see the [module docs](self)).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Guard {
    /// Runs in a row that ended early.
    pub early: u32,
    /// Plays that aren't opened any more.
    pub left_out: BTreeSet<u64>,
    /// The state ([`mark`]) of which only the backgrounds show.
    pub bare: Option<u64>,
}

impl Guard {
    /// The run before this one ended, `state` on; `early`: soon after that came on.
    fn ended(&mut self, state: &ShowState, early: bool) {
        self.early = if early { self.early + 1 } else { 0 };
        if self.early >= 2 {
            self.left_out.extend(plays_of(state));
        }
        if self.early >= 3 {
            self.bare = Some(mark(state));
        }
    }

    /// What people are told of it.
    pub fn says(&self) -> Option<&'static str> {
        match (self.early, self.bare) {
            (0 | 1, _) => None,
            (_, None) => Some(
                "The screens stopped twice in a short time. The videos and sounds that were \
                 playing are left out for now: start them again to try them.",
            ),
            (_, Some(_)) => Some(
                "The screens keep stopping. They show only their backgrounds until something \
                 else is shown.",
            ),
        }
    }

    /// Whether only the backgrounds of `s` show. Another state ends that.
    pub fn applies(&mut self, s: &ShowState) -> bool {
        if self.bare.is_some_and(|b| b != mark(s)) {
            self.bare = None;
        }
        self.left_out.retain(|p| plays_of(s).any(|q| q == *p));
        self.bare.is_some()
    }
}

fn plays_of(s: &ShowState) -> impl Iterator<Item = u64> + '_ {
    [&s.media, &s.slide_media, &s.audio]
        .into_iter()
        .filter_map(|m| m.as_ref()?.play)
}

/// Tells a state from one in which something else is shown.
pub fn mark(s: &ShowState) -> u64 {
    // (Each change of a layer has a number never used again, greater than those before.)
    (s.changes.values())
        .chain(s.slot_changes.values())
        .map(|c| c.seq)
        .max()
        .unwrap_or(0)
}

/// Leaves only the screens' backgrounds of `s`.
pub fn strip(s: &mut ShowState) {
    s.slide = None;
    s.announcements = None;
    s.media = None;
    s.video_input = None;
    s.slide_media = None;
    s.audio = None;
    s.held_slide = None;
    s.held_announcement = None;
    s.props.clear();
    s.messages.clear();
    s.sent = None;
}

/// [`NOW`].
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Now {
    /// The last sign of life, and when what is on came on ([`vesper_clock::now_ns`]).
    alive: u64,
    shown: u64,
    plays: Vec<PlayNow>,
    captures: Captures,
    guard: Guard,
}

/// What the run before this one had on.
pub struct Before {
    /// As control sent it.
    pub told: Vec<ToDisplay>,
    pub captures: Captures,
    pub guard: Guard,
}

impl Before {
    /// The sound card in use.
    pub fn sound(&self) -> Option<AudioDeviceConfig> {
        self.told.iter().find_map(|m| match m {
            ToDisplay::Doc(d) if d.doc.kind == DocumentKind::AudioDeviceConfig => {
                serde_json::from_value(d.body.clone()).ok()
            }
            _ => None,
        })
    }
}

fn read_now(folder: &Path) -> Now {
    std::fs::read(folder.join(NOW))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

/// What a run before this one kept in `folder`, if there was one.
pub fn read(folder: &Path) -> Option<Before> {
    let text = std::fs::read_to_string(folder.join(SHOW)).ok()?;
    let mut told: Vec<ToDisplay> = Vec::new();
    for l in text.lines() {
        match serde_json::from_str(l) {
            Ok(m) => told.push(m),
            Err(e) => {
                tracing::error!("what the screens had on can't be read: {e}");
                return None;
            }
        }
    }
    let mut now = read_now(folder);
    let guard = &mut now.guard;
    for m in &mut told {
        if let ToDisplay::Show(s) = m {
            let s = &mut s.bundle.state;
            let lines = now.plays.iter().map(|p| (p.play, p.line));
            s.playout.transports.extend(lines);
            let lived = now.alive.saturating_sub(now.shown);
            guard.ended(s, u128::from(lived) < EARLY.as_nanos());
        }
    }
    // This run counts from here on, though it may end before it has anything to keep.
    now.shown = vesper_clock::now_ns();
    now.alive = now.shown;
    if let Err(e) = serde_json::to_vec(&now)
        .map_err(std::io::Error::from)
        .and_then(|b| replace(folder, NOW, &b))
    {
        tracing::error!("a run that ends at once can't be counted: {e}");
    }
    Some(Before {
        told,
        captures: now.captures,
        guard: now.guard,
    })
}

/// (Not flushed to the disk: a crash of the machine ends what it is for.)
fn replace(folder: &Path, name: &str, bytes: &[u8]) -> std::io::Result<()> {
    let new = folder.join(format!("{name}.new"));
    std::fs::write(&new, bytes)?;
    std::fs::rename(&new, folder.join(name))
}

enum Keep {
    Doc(Box<Doc>),
    Show(Box<Bundle>),
    Signage(Box<Programme>),
    Fonts(Vec<PathBuf>),
    Discovery(Option<String>),
    Now(Vec<PlayNow>, Captures, Guard),
}

/// The thread that writes the files: nobody waits for the disk.
pub struct Keeper(Sender<Keep>);

impl Keeper {
    pub fn start(folder: &Path) -> std::io::Result<Keeper> {
        let (tx, rx) = channel();
        let folder = folder.to_owned();
        std::thread::Builder::new()
            .name("keep".into())
            .spawn(move || write(&folder, &rx))?;
        Ok(Keeper(tx))
    }

    fn send(&self, k: Keep) {
        let _ = self.0.send(k);
    }

    pub fn doc(&self, d: Doc) {
        self.send(Keep::Doc(Box::new(d)));
    }

    pub fn show(&self, b: Bundle) {
        self.send(Keep::Show(Box::new(b)));
    }

    pub fn signage(&self, p: Box<Programme>) {
        self.send(Keep::Signage(p));
    }

    pub fn fonts(&self, files: Vec<PathBuf>) {
        self.send(Keep::Fonts(files));
    }

    pub fn discovery(&self, server: Option<String>) {
        self.send(Keep::Discovery(server));
    }

    pub fn now(&self, plays: &[PlayNow], captures: Captures, guard: &Guard) {
        self.send(Keep::Now(plays.to_vec(), captures, guard.clone()));
    }
}

/// All that is kept.
#[derive(Default)]
struct All {
    fonts: Option<Vec<PathBuf>>,
    discovery: Option<Option<String>>,
    docs: HashMap<DocRef, Doc>,
    bundle: Option<Box<Bundle>>,
    signage: Option<Box<Programme>>,
}

impl All {
    /// As control would send it.
    fn lines(&self) -> serde_json::Result<Vec<u8>> {
        let mut out = Vec::new();
        let mut line = |m: &ToDisplay| {
            serde_json::to_writer(&mut out, m)?;
            out.push(b'\n');
            serde_json::Result::Ok(())
        };
        if let Some(f) = &self.fonts {
            line(&ToDisplay::Fonts(f.clone()))?;
        }
        if let Some(d) = &self.discovery {
            line(&ToDisplay::Discovery(d.clone()))?;
        }
        for d in self.docs.values() {
            line(&ToDisplay::Doc(d.clone()))?;
        }
        if let Some(b) = &self.bundle {
            let bundle = (**b).clone();
            line(&ToDisplay::Show(Box::new(Show { seq: 0, bundle })))?;
        }
        if let Some(p) = &self.signage {
            line(&ToDisplay::Signage(p.clone()))?;
        }
        Ok(out)
    }
}

fn write(folder: &Path, rx: &Receiver<Keep>) {
    let mut all = All::default();
    // (What [`read`] left there holds until there is news.)
    let mut now = read_now(folder);
    let (mut show_due, mut now_due) = (false, false);
    let mut written = Instant::now();
    let mut said = false;
    let mut put = |name: &str, bytes: serde_json::Result<Vec<u8>>| {
        let done = bytes
            .map_err(std::io::Error::from)
            .and_then(|b| replace(folder, name, &b));
        if let Err(e) = done
            && !std::mem::replace(&mut said, true)
        {
            tracing::error!("what the screens show can't be kept for a crash: {e}");
        }
    };
    loop {
        // (With something to write: no longer than its turn.)
        let wait = if show_due || now_due {
            EVERY.saturating_sub(written.elapsed())
        } else {
            ALIVE
        };
        let mut next = match rx.recv_timeout(wait) {
            Ok(k) => Some(k),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => return,
        };
        while let Some(k) = next {
            match k {
                Keep::Doc(d) => {
                    all.docs.insert(d.doc, *d);
                }
                Keep::Show(b) => {
                    if (all.bundle.as_ref()).is_none_or(|old| mark(&old.state) != mark(&b.state)) {
                        now.shown = vesper_clock::now_ns();
                        now_due = true;
                    }
                    let named: HashSet<&DocRef> = b.docs.iter().collect();
                    all.docs.retain(|d, _| named.contains(d));
                    all.bundle = Some(b);
                    show_due = true;
                }
                Keep::Signage(p) => {
                    all.signage = Some(p);
                    show_due = true;
                }
                Keep::Fonts(f) => {
                    all.fonts = Some(f);
                    show_due = true;
                }
                Keep::Discovery(d) => {
                    all.discovery = Some(d);
                    show_due = true;
                }
                Keep::Now(plays, captures, guard) => {
                    if (&plays, &captures, &guard) != (&now.plays, &now.captures, &now.guard) {
                        (now.plays, now.captures, now.guard) = (plays, captures, guard);
                        now_due = true;
                    }
                }
            }
            next = rx.try_recv().ok();
        }
        let turn = written.elapsed() >= EVERY;
        if (turn && (show_due || now_due)) || written.elapsed() >= ALIVE {
            now.alive = vesper_clock::now_ns();
            if show_due && all.bundle.is_some() {
                put(SHOW, all.lines());
            }
            put(NOW, serde_json::to_vec(&now));
            (show_due, now_due) = (false, false);
            written = Instant::now();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::show::LayerChange;
    use model::Layer;

    fn state(change: u64, play: u64) -> ShowState {
        let mut s = ShowState::default();
        let c = LayerChange {
            seq: change,
            transition: Default::default(),
            at: Instant::now(),
        };
        s.changes.insert(Layer::Media, c);
        s.audio = Some(crate::show::LiveMedia {
            asset: uuid::Uuid::from_u128(7).into(),
            display: Default::default(),
            kind: model::MediaKind::Audio,
            playback: Default::default(),
            transition: None,
            play: Some(play),
            ended: false,
            audio: Default::default(),
        });
        s
    }

    #[test]
    fn a_state_that_kills_the_display_is_left_out_step_by_step() {
        let s = state(5, 50);
        let mut g = Guard::default();
        g.ended(&s, true);
        assert_eq!(
            (g.left_out.len(), g.says()),
            (0, None),
            "once may be chance"
        );
        g.ended(&s, true);
        assert!(g.left_out.contains(&50) && g.bare.is_none());
        assert!(!g.applies(&s) && g.says().is_some());
        g.ended(&s, true);
        assert!(g.applies(&s), "only the backgrounds");
        // It runs like that, and crashes for another reason much later.
        g.ended(&s, false);
        assert!(g.applies(&s) && g.says().is_none());
        // Something else is shown.
        assert!(!g.applies(&state(6, 60)));
        assert!(g.left_out.is_empty() && !g.applies(&s));
    }

    #[test]
    fn what_was_on_is_read_back_as_control_sent_it() {
        let dir = tempfile::tempdir().unwrap();
        assert!(read(dir.path()).is_none());
        let k = Keeper::start(dir.path()).unwrap();
        let bundle = Bundle {
            state: state(5, 50),
            generation: 3,
            docs: Vec::new(),
            paths: Default::default(),
        };
        k.discovery(Some("site".into()));
        k.show(bundle.clone());
        let captures = Captures {
            recording: Some(uuid::Uuid::from_u128(1).into()),
            streams: Vec::new(),
        };
        k.now(&[], captures.clone(), &Guard::default());
        let end = Instant::now() + Duration::from_secs(5);
        let b = loop {
            if let Some(b) = read(dir.path()).filter(|b| b.captures == captures) {
                break b;
            }
            assert!(Instant::now() < end, "written");
            std::thread::sleep(Duration::from_millis(10));
        };
        // Runs that end before they keep anything are counted too.
        let first = b.guard.early;
        assert!(first >= 1, "it ended soon after");
        drop(k);
        std::thread::sleep(Duration::from_millis(300));
        let early = read(dir.path()).unwrap().guard.early;
        assert_eq!(read(dir.path()).unwrap().guard.early, early + 1);
        let shown = b.told.iter().find_map(|m| match m {
            ToDisplay::Show(s) => Some(&s.bundle),
            _ => None,
        });
        assert_eq!(shown, Some(&bundle));
        assert!((b.told.iter()).any(|m| matches!(m, ToDisplay::Discovery(Some(s)) if s == "site")));
    }
}
