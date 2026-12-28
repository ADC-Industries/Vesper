//! What a desk that ended by itself (a crash, a power cut) was doing, for the next start.
//!
//! IDN's desk brings its own settings back from its folder. It doesn't start a recording, a
//! soundcheck, the track player or an export again, and it brings talk and the solos back as
//! they were. So Vesper keeps a mark ([`RUNNING_FILE`]) while one of the former runs, taken away
//! by an orderly end; a start that finds one ([`Cantor::take_up_again`]) records on, into a new
//! recording of the same channels, and says what else was stopped
//! ([`CantorRestarted`], and a notice). Talk and the solos are off after every start.
//!
//! A mark not renewed for [`FRESH`] says nothing about now: the server was off meanwhile.

use super::behind::now_ms;
use super::*;
use protocol::{CantorRecordingAgain, CantorRestarted, CantorStoppedPart};

/// Where the mark is kept, under the data folder.
pub const RUNNING_FILE: &str = "machine/cantor-running.json";

/// How often the mark is written again while nothing about it changes.
const RENEW: Duration = Duration::from_secs(30);

/// How old a mark may be for its recording to go on.
const FRESH: Duration = Duration::from_secs(300);

/// What runs on the desk that ends with it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(super) struct Running {
    recording: Option<Recording>,
    soundcheck: bool,
    player: bool,
    export: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Recording {
    /// The name it was started with: the first one's after a crash, not "Sunday 2" (whose next
    /// would be "Sunday 2 2").
    name: String,
    folder: String,
    path: PathBuf,
}

/// [`RUNNING_FILE`].
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Mark {
    at_ms: i64,
    #[serde(flatten)]
    running: Running,
}

/// How the mark stands.
#[derive(Default)]
pub(super) struct Kept {
    /// As last written, and when.
    written: Option<(Running, Instant)>,
    /// The name of the recording that goes on from one cut off, by its folder.
    name_of: Option<(String, String)>,
}

impl Running {
    fn of(console: &Console, name_of: &Option<(String, String)>) -> Running {
        let state = console.state();
        let record = &state["record"];
        // (One that stopped by itself is told and closed on its own: `alerts`.)
        let recording = (record["error"].is_null())
            .then(|| record["folder"].as_str())
            .flatten()
            .map(|folder| Recording {
                name: match name_of {
                    Some((f, name)) if f == folder => name.clone(),
                    _ => folder.to_owned(),
                },
                folder: folder.to_owned(),
                path: record["path"].as_str().unwrap_or_default().into(),
            });
        Running {
            recording,
            soundcheck: !state["soundcheck"].is_null(),
            player: !console.player_state().is_null(),
            export: !console.render_state()["running"].is_null(),
        }
    }

    fn stopped(&self) -> Vec<CantorStoppedPart> {
        [
            (self.soundcheck, CantorStoppedPart::Soundcheck),
            (self.player, CantorStoppedPart::Player),
            (self.export, CantorStoppedPart::Export),
        ]
        .into_iter()
        .filter_map(|(on, what)| on.then_some(what))
        .collect()
    }
}

/// What people are told.
fn said(r: &CantorRestarted) -> String {
    let mut s =
        "The sound desk of Cantor | Live stopped by itself and runs again. Talk and solo are off."
            .to_owned();
    match &r.recording {
        Some(CantorRecordingAgain {
            before,
            now: Some(now),
        }) => s.push_str(&format!(
            " The recording “{before}” was cut off and goes on as “{now}”."
        )),
        Some(CantorRecordingAgain { before, now: None }) => s.push_str(&format!(
            " The recording “{before}” was cut off and couldn't be started again: press Record in Cantor | Live."
        )),
        None => {}
    }
    for what in &r.stopped {
        s.push_str(match what {
            CantorStoppedPart::Soundcheck => " The soundcheck was stopped: the stage is live.",
            CantorStoppedPart::Player => " The track player was stopped.",
            CantorStoppedPart::Export => " The export of a recording was stopped.",
        });
    }
    s
}

/// Talk (with the PA's dim) and every solo off, on a desk that is just up: nobody is there who
/// turned them on. `talker`: a PC's talkback microphone is connected (the desk was started again
/// under it): its talk is left to it.
pub(super) fn talk_and_solo_off(console: &Console, talker: bool) {
    let t = &console.settings().talkback;
    if !talker && (t.on || t.dim_main != 0.0) {
        talk_off(console);
    }
    if let Err(e) = console.clear_solo() {
        tracing::warn!("Cantor: the solos couldn't be turned off: {e}");
    }
}

impl Cantor {
    /// Keeps the mark as the desk is now (the watcher, about twice a second).
    pub(super) fn keep_running(&self, desk: &Desk) {
        let mut kept = lock(&self.running);
        if desk.stop.load(Ordering::SeqCst) {
            return;
        }
        let now = Running::of(&desk.console, &kept.name_of);
        let idle = now == Running::default();
        match &kept.written {
            None if idle => return,
            Some((was, at)) if *was == now && at.elapsed() < RENEW => return,
            _ => {}
        }
        if idle {
            self.remove_mark(&mut kept);
            return;
        }
        let mark = Mark {
            at_ms: now_ms(),
            running: now.clone(),
        };
        let path = self.root.join(RUNNING_FILE);
        let written = serde_json::to_vec(&mark)
            .map_err(|e| e.to_string())
            .and_then(|b| vesper_core::fs::write_atomic(&path, &b).map_err(|e| e.to_string()));
        if let Err(e) = written {
            // (Tried again with the next renewal.)
            tracing::warn!("Cantor: what runs on the desk couldn't be kept: {e}");
        }
        kept.written = Some((now, Instant::now()));
    }

    /// The desk was stopped in order: nothing of it is to go on.
    pub(super) fn nothing_running(&self) {
        self.remove_mark(&mut lock(&self.running));
    }

    fn remove_mark(&self, kept: &mut Kept) {
        *kept = Kept::default();
        let path = self.root.join(RUNNING_FILE);
        if let Err(e) = std::fs::remove_file(&path)
            && e.kind() != std::io::ErrorKind::NotFound
        {
            tracing::warn!("{} can't be removed: {e}", path.display());
        }
    }

    /// `desk` is just up. Did the one before it end by itself while something ran? Then its
    /// recording goes on as a new one, and people are told what became of the rest.
    pub(super) fn take_up_again(&self, desk: &Desk) {
        let path = self.root.join(RUNNING_FILE);
        let Ok(bytes) = std::fs::read(&path) else {
            return;
        };
        self.nothing_running();
        let mark: Mark = match serde_json::from_slice(&bytes) {
            Ok(m) => m,
            Err(e) => return tracing::warn!("{} is not readable, ignored: {e}", path.display()),
        };
        // (A clock set back meanwhile: taken for now.)
        let age = now_ms().saturating_sub(mark.at_ms);
        if age > FRESH.as_millis() as i64 {
            tracing::info!(
                "Cantor: what ran on the desk {} s ago isn't taken up",
                age / 1000
            );
            return;
        }
        let stopped = mark.running.stopped();
        let recording = (mark.running.recording).map(|r| self.record_on(desk, r));
        if recording.is_none() && stopped.is_empty() {
            return;
        }
        let at = now_ms();
        let restarted = CantorRestarted {
            id: at,
            at_ms: at,
            recording,
            stopped,
        };
        let message = said(&restarted);
        tracing::warn!("{message}");
        {
            let mut inner = lock(&self.inner);
            inner.restarted = Some(restarted);
            inner.config += 1;
        }
        self.host().notice(Some(message));
    }

    /// Starts a recording of the channels `r` had, under its name (IDN adds a number).
    fn record_on(&self, desk: &Desk, r: Recording) -> CantorRecordingAgain {
        let channels: Vec<u16> = recordings::tracks_of(&idn_library::recording::facts(&r.path))
            .iter()
            .map(|t| t.channel)
            .collect();
        let mut body = json!({"name": r.name});
        if !channels.is_empty() {
            body["channels"] = json!(channels);
        }
        // (One that can't be started is a warning of its own.)
        let now = self.record_start(desk, &body).ok().and_then(|()| {
            desk.console.state()["record"]["folder"]
                .as_str()
                .map(str::to_owned)
        });
        if let Some(folder) = &now {
            lock(&self.running).name_of = Some((folder.clone(), r.name));
        }
        CantorRecordingAgain {
            before: r.folder,
            now,
        }
    }

    /// Puts the word about restart `id` aside.
    pub(super) fn dismiss_restarted(&self, id: i64) {
        {
            let mut inner = lock(&self.inner);
            if inner.restarted.take_if(|r| r.id == id).is_none() {
                return;
            }
            inner.config += 1;
        }
        self.host().notice(None);
        self.publish();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn people_are_told_what_became_of_what_ran() {
        let r = |now: Option<&str>| CantorRestarted {
            recording: Some(CantorRecordingAgain {
                before: "Evening".into(),
                now: now.map(str::to_owned),
            }),
            stopped: vec![CantorStoppedPart::Soundcheck],
            ..Default::default()
        };
        let s = said(&r(Some("Evening 2")));
        assert!(
            s.contains("“Evening” was cut off and goes on as “Evening 2”"),
            "{s}"
        );
        assert!(
            s.contains("Talk and solo are off") && s.contains("soundcheck was stopped"),
            "{s}"
        );
        assert!(said(&r(None)).contains("press Record"));
    }

    #[test]
    fn a_mark_reads_back_and_an_unknown_one_is_empty() {
        let m = Mark {
            at_ms: 5,
            running: Running {
                recording: Some(Recording {
                    name: "Evening".into(),
                    folder: "Evening 2".into(),
                    path: "/x/Evening 2".into(),
                }),
                soundcheck: false,
                player: true,
                export: false,
            },
        };
        let back: Mark = serde_json::from_slice(&serde_json::to_vec(&m).unwrap()).unwrap();
        assert_eq!((back.at_ms, back.running), (5, m.running));
        let other: Mark = serde_json::from_str("{}").unwrap();
        assert_eq!(other.running, Running::default());
    }
}
