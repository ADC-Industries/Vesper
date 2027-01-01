//! Cantor Live's recordings (`GET /cantor/recordings`, `/cantor/peaks`, `PATCH` / `DELETE
//! /cantor/recordings/{name}`): the desk's multitrack recordings as IDN's desk makes them, and
//! what Vesper adds around them.
//!
//! - **Where they go:** the desk is given the Codex's media library ([`Cantor::follow_library`]:
//!   IDN's `ConsoleConfig::library` at a start, `Console::use_library` later) while this box
//!   hosts the Codex and its library is open. New recordings then go in the library's
//!   `Recordings/` (IDN's default `recordings_place`), each one library item of kind
//!   `recording`, which the Codex's media browser doesn't list (it lists only
//!   the Codex's `MEDIA_KINDS`) and IDN never syncs between campuses. Without the
//!   library (a show box, a library that didn't open): the desk's own folder.
//! - **The list** is the desk's (`Console::recordings`, both places), each read in full with
//!   IDN's `idn_library::recording::facts` (tracks with their channels, size, start); the one
//!   being made (the state's `record`, which the desk's list leaves out) first, `growing`.
//! - **Rename and delete** are the library's (`LibraryServer::set_info`'s title, `delete` into
//!   its trash): only for recordings in the library. IDN has neither for the desk's own
//!   folder (a gap, queued to IDN's maintainers), so Vesper offers neither there.
//! - **Waveforms** are IDN's peaks (`Console::peaks`), one track or every track together.
//! - **Markers** come with each recording (the desk's list's `markers`, the state's `record`'s
//!   for the one being made); [`super::markers`] places and changes them.

use super::*;
use protocol::{
    CANTOR_MAX_PEAK_POINTS, CANTOR_MAX_RECORDING_TITLE, CantorPeaks, CantorRecording,
    CantorRecordingPlace, CantorRecordingTrack, CantorRecordings,
};

/// The fewest samples a waveform pair covers (IDN's peaks files: a pair every 256 samples).
const PEAK_STEP: u64 = 256;

/// A recording found on the desk: its folder, place, whether it is being made.
struct Found {
    dir: Option<PathBuf>,
    place: CantorRecordingPlace,
    /// Being made now: the state's `record` (its length so far).
    recording: Option<f64>,
}

impl Cantor {
    /// Gives the desk the Codex's media library while its recordings go there
    /// ([`Host::library_root`]) or takes it away; a running desk is told at once (IDN's
    /// `use_library`). Called at the server's start and every site tick.
    pub fn follow_library(&self) {
        let root = self.host().library_root();
        let changed = {
            let mut l = lock(&self.library);
            let changed = *l != root;
            *l = root.clone();
            changed
        };
        if changed && let Some(d) = lock(&self.inner).desk.clone() {
            tracing::info!(library = ?root, "Cantor: the desk's recordings place follows the media library");
            d.console.use_library(root);
        }
    }

    /// The media library's root the desk is given (`None`: none).
    pub(super) fn library_root(&self) -> Option<PathBuf> {
        lock(&self.library).clone()
    }

    /// The desk is recording now.
    pub fn is_recording(&self) -> bool {
        let desk = lock(&self.inner).desk.clone();
        desk.is_some_and(|d| is_recording(&d.console.state()))
    }

    /// The recording being made: its name and its length so far, seconds.
    pub fn recording_now(&self) -> Option<(String, f64)> {
        let desk = lock(&self.inner).desk.clone()?;
        recording_now(&desk.console.state()).map(|r| (r.folder, r.seconds))
    }

    /// The recording the soundcheck plays now.
    pub fn soundcheck(&self) -> Option<String> {
        let desk = lock(&self.inner).desk.clone()?;
        let state = desk.console.state();
        state["soundcheck"]["name"].as_str().map(str::to_string)
    }

    /// A soundcheck with recording `name` needs its sound here: asked back when it is only in
    /// the cloud, and refused until it has come.
    pub(super) fn needs_sound(&self, name: &str) -> Result<(), ApiError> {
        let items = self.host().library_items(&[library_path(name)]);
        let Some(item) = items.into_iter().flatten().flatten().next() else {
            return Ok(());
        };
        if !item.in_cloud {
            return Ok(());
        }
        let back = self.host().library_bring_back(&item.id);
        Err(ApiError::new(
            ErrorCode::Conflict,
            match back {
                Ok(()) => format!(
                    "\"{name}\" is in the cloud. It is on its way back: start the soundcheck again once it is here"
                ),
                Err(e) => format!("\"{name}\" is in the cloud and can't come back now: {e}"),
            },
        ))
    }

    /// The desk's recordings, newest first, the one being made first (`problem` while the desk
    /// doesn't run), with the media library's titles and ids.
    pub fn recordings(&self) -> CantorRecordings {
        let desk = match self.desk() {
            Ok(d) => d,
            Err(e) => {
                return CantorRecordings {
                    problem: Some(e.message),
                    ..Default::default()
                };
            }
        };
        let c = &desk.console;
        let state = c.state();
        let mut out = Vec::new();
        if let Some(now) = recording_now(&state) {
            let dir = PathBuf::from(&now.path);
            let place = place_of(c, &dir);
            let facts = idn_library::recording::facts(&dir);
            let mut r = from_facts(&now.folder, place, &facts, now.seconds);
            r.growing = true;
            r.bytes = r.bytes.or(now.bytes);
            r.markers = super::markers::markers_in(&state["record"]["markers"]);
            out.push(r);
        }
        for v in c.recordings() {
            let Some(name) = v["name"].as_str() else {
                continue;
            };
            if out.iter().any(|r| r.name == name) {
                continue;
            }
            let place = if v["place"] == "library" {
                CantorRecordingPlace::Library
            } else {
                CantorRecordingPlace::Folder
            };
            let seconds = v["seconds"].as_f64().unwrap_or(0.0);
            let facts = folder_of(c, name, place)
                .map(|d| idn_library::recording::facts(&d))
                .unwrap_or(Value::Null);
            let mut r = from_facts(name, place, &facts, seconds);
            r.peaks = v["peaks"].as_bool().unwrap_or(false);
            r.markers = super::markers::markers_in(&v["markers"]);
            if r.tracks.is_empty() {
                // Facts unreadable: the desk's own labels ("Name → In 3"), numbered in order.
                r.tracks = v["tracks"]
                    .as_array()
                    .map(|a| {
                        a.iter()
                            .enumerate()
                            .map(|(i, t)| CantorRecordingTrack {
                                channel: i as u16 + 1,
                                name: t.as_str().unwrap_or_default().to_string(),
                            })
                            .collect()
                    })
                    .unwrap_or_default();
            }
            out.push(r);
        }
        // A recording the desk just finished is in the library's folder before the library has
        // looked there: it looks again now (at most every few seconds), as for a file copied in.
        if self.name_from_library(&mut out)
            && out.iter().any(|r| {
                r.place == CantorRecordingPlace::Library && !r.growing && r.library_id.is_none()
            })
        {
            let due = {
                let mut last = lock(&self.library_rescan);
                let due = last.is_none_or(|t| t.elapsed() >= LIBRARY_RESCAN_EVERY);
                if due {
                    *last = Some(Instant::now());
                }
                due
            };
            if due && self.host().library_rescan() {
                self.name_from_library(&mut out);
            }
        }
        CantorRecordings {
            recordings: out,
            library: c.library_recordings().is_some() && c.settings().recordings_place != "folder",
            problem: None,
        }
    }

    /// Gives each of `list` in the media library its id and title there; `false` while the
    /// library isn't on this server.
    fn name_from_library(&self, list: &mut [CantorRecording]) -> bool {
        let mut there: Vec<&mut CantorRecording> = list
            .iter_mut()
            .filter(|r| r.place == CantorRecordingPlace::Library)
            .collect();
        let paths: Vec<String> = there.iter().map(|r| library_path(&r.name)).collect();
        let Some(items) = self.host().library_items(&paths) else {
            return false;
        };
        for (r, item) in there.iter_mut().zip(items) {
            let Some(item) = item else { continue };
            if let Some(t) = item.title.filter(|t| !t.trim().is_empty()) {
                r.title = t;
            }
            r.library_id = Some(item.id);
            r.transcripts = item.transcripts;
            r.in_cloud = item.in_cloud;
        }
        true
    }

    /// Recording `name`'s waveform at about `points` pairs: track `track` (its channel), or every
    /// track together (the loudest at each point). `404` for a recording or track the desk
    /// doesn't have.
    pub fn peaks(
        &self,
        name: &str,
        track: Option<u16>,
        points: u32,
    ) -> Result<CantorPeaks, ApiError> {
        let desk = self.desk()?;
        let c = &desk.console;
        let found = find(c, name)?;
        let facts = found
            .dir
            .as_deref()
            .map(idn_library::recording::facts)
            .unwrap_or(Value::Null);
        let rate = facts["rate"]
            .as_u64()
            .unwrap_or(u64::from(CANTOR_SAMPLE_RATE));
        let seconds = found
            .recording
            .unwrap_or_else(|| facts["seconds"].as_f64().unwrap_or(0.0));
        let frames = (seconds * rate as f64).max(0.0) as u64;
        let points = u64::from(points.clamp(1, CANTOR_MAX_PEAK_POINTS));
        let level = frames.div_ceil(points).div_ceil(PEAK_STEP).max(1) * PEAK_STEP;
        let channels: Vec<u16> = match track {
            Some(t) => vec![t],
            None => tracks_of(&facts).iter().map(|t| t.channel).collect(),
        };
        let mut out = CantorPeaks {
            rate: rate as u32,
            level: level as u32,
            frames,
            growing: found.recording.is_some(),
            ..Default::default()
        };
        for ch in channels {
            let p = c
                .peaks(name, usize::from(ch), Some(level as u32), None, None, None)
                .map_err(|e| ApiError::new(ErrorCode::NotFound, e))?;
            if let Some(l) = p["level"].as_u64() {
                out.level = l as u32;
            }
            out.frames = out.frames.max(p["frames"].as_u64().unwrap_or(0));
            out.growing |= p["growing"].as_bool().unwrap_or(false);
            merge(&mut out.min, &p["min"], i8::min);
            merge(&mut out.max, &p["max"], i8::max);
        }
        Ok(out)
    }

    /// Gives a recording in the media library a title (empty: its name again). `409` for one
    /// in the desk's own folder (IDN renames none there).
    pub fn rename_recording(&self, name: &str, title: &str) -> Result<CantorRecordings, ApiError> {
        let title = title.trim();
        if title.chars().count() > CANTOR_MAX_RECORDING_TITLE {
            return Err(ApiError::invalid(
                "title",
                format!("a recording's name is at most {CANTOR_MAX_RECORDING_TITLE} characters"),
            ));
        }
        let id = self.library_item(name, "renamed")?;
        let title = if title.is_empty() { name } else { title };
        self.host()
            .library_set_title(&id, title)
            .map_err(library_refused)?;
        Ok(self.recordings())
    }

    /// Deletes a recording in the media library (into the library's trash, by `by`). `409`
    /// while it is being made or plays in the soundcheck, and for one in the desk's own folder.
    pub fn delete_recording(&self, name: &str, by: &str) -> Result<CantorRecordings, ApiError> {
        {
            let desk = self.desk()?;
            let state = desk.console.state();
            if recording_now(&state).is_some_and(|r| r.folder == name) {
                return Err(ApiError::new(
                    ErrorCode::Conflict,
                    "this recording is still being made: stop the recording first",
                ));
            }
            if state["soundcheck"]["name"].as_str() == Some(name) {
                return Err(ApiError::new(
                    ErrorCode::Conflict,
                    "this recording plays in the soundcheck: end the soundcheck first",
                ));
            }
        }
        let id = self.library_item(name, "deleted")?;
        self.host()
            .library_delete(&id, by)
            .map_err(library_refused)?;
        Ok(self.recordings())
    }

    /// Recording `name`'s library item: `404` when the desk has no such recording, `409` when
    /// it is in the desk's own folder or the library isn't here.
    fn library_item(&self, name: &str, what: &str) -> Result<String, ApiError> {
        let desk = self.desk()?;
        let found = find(&desk.console, name)?;
        if found.place == CantorRecordingPlace::Folder {
            return Err(ApiError::new(
                ErrorCode::Conflict,
                format!(
                    "\"{name}\" is in the desk's own folder, not the media library: only recordings in the media library can be {what}"
                ),
            ));
        }
        let items = self.host().library_items(&[library_path(name)]);
        let items = items.ok_or_else(|| {
            ApiError::new(
                ErrorCode::Conflict,
                "the media library isn't on this server now",
            )
        })?;
        let item = items.into_iter().next().flatten().ok_or_else(|| {
            ApiError::new(
                ErrorCode::Conflict,
                format!("the media library hasn't listed \"{name}\" yet: try again in a moment"),
            )
        })?;
        Ok(item.id)
    }
}

/// The recording being made, from the desk's state's `record`.
struct Now {
    folder: String,
    path: String,
    seconds: f64,
    bytes: Option<u64>,
}

fn recording_now(state: &Value) -> Option<Now> {
    let r = &state["record"];
    Some(Now {
        folder: r["folder"].as_str()?.to_string(),
        path: r["path"].as_str()?.to_string(),
        seconds: r["seconds"].as_f64().unwrap_or(0.0),
        bytes: r["bytes"].as_u64(),
    })
}

/// Whether the desk is recording now (its state's `record`).
pub(super) fn is_recording(state: &Value) -> bool {
    recording_now(state).is_some()
}

/// The library's place, or the desk's folder, of a recording's folder `dir`.
fn place_of(c: &Console, dir: &Path) -> CantorRecordingPlace {
    match (c.library_recordings(), dir.parent()) {
        (Some(lib), Some(parent)) if lib == parent => CantorRecordingPlace::Library,
        _ => CantorRecordingPlace::Folder,
    }
}

fn folder_of(c: &Console, name: &str, place: CantorRecordingPlace) -> Option<PathBuf> {
    match place {
        CantorRecordingPlace::Library => c.library_recordings().map(|d| d.join(name)),
        CantorRecordingPlace::Folder => Some(c.folder_recordings().join(name)),
    }
}

/// `404` when the desk has no recording `name` (neither the one being made nor one listed).
pub(super) fn find_recording(c: &Console, name: &str) -> Result<(), ApiError> {
    find(c, name).map(|_| ())
}

/// Recording `name` on the desk: the one being made, or one of its list (`404` none).
fn find(c: &Console, name: &str) -> Result<Found, ApiError> {
    if let Some(now) = recording_now(&c.state()).filter(|r| r.folder == name) {
        let dir = PathBuf::from(now.path);
        return Ok(Found {
            place: place_of(c, &dir),
            dir: Some(dir),
            recording: Some(now.seconds),
        });
    }
    let v = c
        .recordings()
        .into_iter()
        .find(|v| v["name"].as_str() == Some(name))
        .ok_or_else(|| {
            ApiError::new(
                ErrorCode::NotFound,
                format!("the desk has no recording named \"{name}\""),
            )
        })?;
    let place = if v["place"] == "library" {
        CantorRecordingPlace::Library
    } else {
        CantorRecordingPlace::Folder
    };
    Ok(Found {
        dir: folder_of(c, name, place),
        place,
        recording: None,
    })
}

/// A recording's library path: its folder in the library's `Recordings/`.
pub fn library_path(name: &str) -> String {
    format!("{}/{name}", idn_library::recording::FOLDER)
}

pub(super) fn tracks_of(facts: &Value) -> Vec<CantorRecordingTrack> {
    facts["tracks"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|t| {
                    Some(CantorRecordingTrack {
                        channel: u16::try_from(t["channel"].as_u64()?).ok()?,
                        name: t["name"].as_str().unwrap_or_default().to_string(),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// A recording as IDN's facts read it (`seconds` the desk's own figure when the facts have
/// none: a recording still being written has no lengths in its headers yet).
fn from_facts(
    name: &str,
    place: CantorRecordingPlace,
    facts: &Value,
    seconds: f64,
) -> CantorRecording {
    let read = facts["seconds"].as_f64().filter(|s| *s > 0.0);
    CantorRecording {
        name: name.to_string(),
        title: name.to_string(),
        place,
        started: facts["start"].as_str().map(str::to_string),
        seconds: read.unwrap_or(seconds),
        bytes: facts["bytes"].as_u64(),
        tracks: tracks_of(facts),
        growing: facts["growing"].as_bool().unwrap_or(false),
        peaks: false,
        library_id: None,
        in_cloud: false,
        transcripts: Vec::new(),
        markers: Vec::new(),
    }
}

/// How often a list looks at the library's folder again for a finished recording it doesn't
/// know yet.
const LIBRARY_RESCAN_EVERY: Duration = Duration::from_secs(3);

/// Folds a track's peaks (`v`, numbers −127..127) into `into`, point by point with `pick`.
fn merge(into: &mut Vec<i8>, v: &Value, pick: fn(i8, i8) -> i8) {
    let Some(a) = v.as_array() else { return };
    for (i, x) in a.iter().enumerate() {
        let x = x.as_i64().unwrap_or(0).clamp(-127, 127) as i8;
        match into.get_mut(i) {
            Some(y) => *y = pick(*y, x),
            None => into.push(x),
        }
    }
}

/// The library's refusal (held in use, being written, …).
fn library_refused(e: String) -> ApiError {
    ApiError::new(ErrorCode::Conflict, e)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn facts_become_a_recording_and_peaks_fold_track_by_track() {
        let facts = json!({
            "bytes": 1967989, "format": "float32", "growing": false, "rate": 48000,
            "seconds": 2.04, "start": "2026-12-16 04.40",
            "tracks": [
                {"bytes": 391226, "channel": 1, "file": "01 Tone A.wav", "input": 1, "name": "Tone A"},
                {"bytes": 391226, "channel": 5, "file": "05 Tone B.wav", "input": 9, "name": "Tone B"},
            ]
        });
        let r = from_facts("Rehearsal", CantorRecordingPlace::Library, &facts, 1.0);
        assert_eq!(r.seconds, 2.04);
        assert_eq!(r.started.as_deref(), Some("2026-12-16 04.40"));
        assert_eq!(r.bytes, Some(1967989));
        assert_eq!(
            r.tracks.iter().map(|t| t.channel).collect::<Vec<_>>(),
            [1, 5],
            "the channels, not the inputs"
        );
        // Being written: no length in the headers yet, the desk's own figure.
        let growing = json!({"seconds": 0.0, "growing": true, "tracks": []});
        let r = from_facts("Now", CantorRecordingPlace::Folder, &growing, 3.5);
        assert_eq!((r.seconds, r.growing), (3.5, true));
        assert!(
            from_facts("X", CantorRecordingPlace::Folder, &Value::Null, 0.0)
                .tracks
                .is_empty()
        );

        let mut min = Vec::new();
        let mut max = Vec::new();
        merge(&mut min, &json!([-10, -64, -3]), i8::min);
        merge(&mut max, &json!([10, 64, 3]), i8::max);
        merge(&mut min, &json!([-40, -1, -3, -127, -200]), i8::min);
        merge(&mut max, &json!([2, 100, 3, 1]), i8::max);
        assert_eq!(min, [-40, -64, -3, -127, -127]);
        assert_eq!(max, [10, 100, 3, 1]);
        assert_eq!(library_path("Sunday"), "Recordings/Sunday");
        assert!(is_recording(
            &json!({"record": {"folder": "A", "path": "/x/A"}})
        ));
        assert!(!is_recording(&json!({"record": null})));
    }
}
