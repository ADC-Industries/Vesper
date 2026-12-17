//! Cantor Live's track player (lane CANTOR-LIVE-3, L8): backing tracks with a click for the
//! musicians' in-ears, played by IDN's desk (its track player, §M.32).
//!
//! - **Where tracks live:** the desk's tracks folder, `machine/cantor/tracks/` ([`TRACKS_DIR`],
//!   IDN's `ConsoleConfig::tracks`), a folder per track: its WAV stems and `track.json` (name,
//!   tempo, time signature, count-in, stems with their roles, sections) as IDN defines it. IDN's
//!   media library has no kind for tracks, so they aren't media items: never in the Codex's media
//!   browser, never synced between campuses, not in settings backups (the backup takes only the
//!   desk folder's own JSON files).
//! - **Getting them there:** the app uploads a folder of WAVs file by file (`PUT
//!   /cantor/tracks/{folder}/files/{file}`, streamed to disk); a folder that comes with its own
//!   `track.json` is played as it is; else the operator enters the tempo, time signature, which
//!   stem is the click, the guide and each other role, and the sections, and Vesper writes
//!   `track.json` (`PUT /cantor/tracks/{folder}`).
//! - **Playing** is IDN's: `player_load` (the set list), `player_play`, `_pause`, `_stop` (with a
//!   fade), `_next` (no gap), `_jump` (at the bar line or at once), `_loop` (vamp a section),
//!   `_count_in` (the desk's click) through `PATCH /cantor` (operators); which desk channel each
//!   stem role plays on (`player_patch`) and the channels for the ears only (`channel
//!   {iem_only}`: the IEM mixes only, never main, groups, auxes, FX, stream, matrix or a
//!   recording) are admins'. The player and a soundcheck are one at a time.
//! - **A slide starts a track** ([`Cantor::start_track`], the slide action "Start track"): the
//!   set list kept by Vesper is loaded from that track on (the track alone when it isn't in the
//!   set; tracks gone or unplayable left out) and played, counted in first: by the track's own
//!   count-in when it has one, else by one bar of the desk's click. A track already in the
//!   player's loaded set is played there without loading again, except when the desk's click
//!   counts it in (IDN's count-in starts the track the player is at; it names none).

use super::*;
use protocol::{
    CANTOR_MAX_SECTIONS, CANTOR_MAX_STEMS, CantorCountIn, CantorTrack, CantorTrackSection,
    CantorTrackStem, CantorTracks, PutCantorTrack,
};

/// The desk's tracks folder under the data folder.
pub const TRACKS_DIR: &str = "machine/cantor/tracks";

/// IDN's track description in a track's folder.
pub const TRACK_FILE: &str = idn_mixer::player::track::TRACK_FILE;

/// The longest folder or file name taken (characters).
const MAX_NAME: usize = 100;

/// The most tracks in a set list.
pub const MAX_SET: usize = 64;

/// Bars of the desk's click a slide's "Start track" counts in.
pub const SLIDE_COUNT_IN_BARS: u32 = 1;

/// `track.json` as IDN reads it (its documented keys).
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
struct TrackJson {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    tempo_bpm: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    time_signature: Option<[u32; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    count_in: Option<String>,
    #[serde(default)]
    stems: Vec<StemJson>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    sections: Vec<SectionJson>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
struct StemJson {
    file: String,
    role: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    name: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
struct SectionJson {
    name: String,
    at: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    kind: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    color: Option<String>,
}

impl Cantor {
    /// The desk's tracks folder.
    pub fn tracks_dir(&self) -> PathBuf {
        self.root.join(TRACKS_DIR)
    }

    /// The tracks in the desk's tracks folder, by folder name (`problem` while the desk doesn't
    /// run).
    pub fn tracks(&self) -> CantorTracks {
        let dir = self.tracks_dir();
        let desk = match self.desk() {
            Ok(d) => d,
            Err(e) => {
                return CantorTracks {
                    folder: dir.display().to_string(),
                    problem: Some(e.message),
                    ..Default::default()
                };
            }
        };
        let read = desk.console.tracks();
        drop(desk);
        CantorTracks {
            tracks: list(&dir, &read),
            folder: dir.display().to_string(),
            problem: None,
        }
    }

    /// Where stem `file` of track `folder` goes (the folder made when new): written into a part
    /// file first and put in place by [`Cantor::track_file_put`].
    pub fn track_file_path(&self, folder: &str, file: &str) -> Result<PathBuf, ApiError> {
        check_folder(folder)?;
        check_wav_name(file)?;
        self.desk()?;
        let dir = self.tracks_dir().join(folder);
        std::fs::create_dir_all(&dir).map_err(|e| {
            ApiError::new(
                ErrorCode::Internal,
                format!("the track's folder can't be made: {e}"),
            )
        })?;
        Ok(dir.join(file))
    }

    /// A stem written whole at `part` put in place at `path` ([`put_stem`]), and the tracks
    /// list after.
    pub fn track_file_put(&self, part: &Path, path: &Path) -> Result<CantorTracks, ApiError> {
        put_stem(part, path)?;
        Ok(self.tracks())
    }

    /// Writes track `folder`'s `track.json` from what the operator entered.
    pub fn put_track(&self, folder: &str, t: &PutCantorTrack) -> Result<CantorTracks, ApiError> {
        check_folder(folder)?;
        self.desk()?;
        let dir = self.tracks_dir().join(folder);
        let files = wav_files(&dir);
        if files.is_empty() {
            return Err(ApiError::new(
                ErrorCode::NotFound,
                format!("the track \"{folder}\" has no WAV files: add its stems first"),
            ));
        }
        let json = track_json(folder, t, &files)?;
        let bytes = serde_json::to_vec_pretty(&json)
            .map_err(|e| ApiError::new(ErrorCode::Internal, e.to_string()))?;
        crate::store::write_atomic(&dir.join(TRACK_FILE), &bytes).map_err(|e| {
            ApiError::new(
                ErrorCode::Internal,
                format!("the track's description can't be written: {e}"),
            )
        })?;
        Ok(self.tracks())
    }

    /// Deletes track `folder` (its whole folder). `409` while it is in the player's set list.
    pub fn delete_track(&self, folder: &str) -> Result<CantorTracks, ApiError> {
        check_folder(folder)?;
        let desk = self.desk()?;
        if loaded_folders(&desk.console.state())
            .iter()
            .any(|f| f == folder)
        {
            return Err(ApiError::new(
                ErrorCode::Conflict,
                format!("\"{folder}\" is in the player's set list: unload the player first"),
            ));
        }
        drop(desk);
        let dir = self.tracks_dir().join(folder);
        if !dir.is_dir() {
            return Err(ApiError::new(
                ErrorCode::NotFound,
                format!("there is no track \"{folder}\""),
            ));
        }
        std::fs::remove_dir_all(&dir).map_err(|e| {
            ApiError::new(
                ErrorCode::Internal,
                format!("the track couldn't be deleted: {e}"),
            )
        })?;
        // Out of Vesper's set list too.
        match self.update_doc(|d| {
            let before = d.set_list.len();
            d.set_list.retain(|f| f != folder);
            d.set_list.len() != before
        }) {
            Ok(true) => self.publish(),
            Ok(false) => {}
            Err(e) => tracing::warn!("Cantor: the set list kept \"{folder}\": {}", e.message),
        }
        Ok(self.tracks())
    }

    /// Starts track `folder` (a slide's "Start track"): Vesper's set list loaded from that
    /// track on (the track alone when it isn't in it) and played, counted in first when
    /// `count_in` (the track's own count-in, else [`SLIDE_COUNT_IN_BARS`] of the desk's click).
    /// `409` while a soundcheck plays a recording; `404` a track the folder doesn't have.
    pub fn start_track(&self, folder: &str, count_in: bool) -> Result<(), ApiError> {
        check_folder(folder)?;
        let desk = self.desk()?;
        let c = &desk.console;
        let state = c.state();
        if !state["soundcheck"].is_null() {
            return Err(ApiError::new(
                ErrorCode::Conflict,
                "a soundcheck plays a recording: end the soundcheck before starting a track",
            ));
        }
        let read = c.tracks();
        let info = read.iter().find(|t| t["folder"] == folder).ok_or_else(|| {
            ApiError::new(
                ErrorCode::NotFound,
                format!("there is no track \"{folder}\""),
            )
        })?;
        if let Some(e) = info["error"].as_str() {
            return Err(ApiError::new(ErrorCode::Conflict, e.to_string()));
        }
        let own = info["count_in"] == "own";
        let desk_count_in = count_in && !own;
        if !desk_count_in && loaded_folders(&state).iter().any(|f| f == folder) {
            // In the loaded set: played there, from its start.
            c.player_play(Some(folder), None).map_err(refused)?;
        } else {
            let playable: Vec<&str> = read
                .iter()
                .filter(|t| t["error"].is_null())
                .filter_map(|t| t["folder"].as_str())
                .collect();
            let set = lock(&self.inner).doc.set_list.clone();
            let load = set_from(&set, folder, &playable);
            c.player_load(&load).map_err(refused)?;
            if desk_count_in {
                c.player_count_in(SLIDE_COUNT_IN_BARS).map_err(refused)?;
            } else {
                c.player_play(None, None).map_err(refused)?;
            }
        }
        drop(desk);
        self.publish();
        Ok(())
    }

    /// Vesper's set list (the Tracks page's order): the track folders, each once.
    pub(super) fn set_set_list(&self, tracks: Vec<String>) -> Result<(), ApiError> {
        self.update_doc(|d| {
            let changed = d.set_list != tracks;
            d.set_list = tracks;
            changed
        })?;
        Ok(())
    }
}

/// [`super::commands::SET_LIST`]'s body: the folders, each a track name, once, at most
/// [`MAX_SET`].
pub fn set_list_body(body: &Value) -> Result<Vec<String>, ApiError> {
    let list = body
        .get("tracks")
        .and_then(Value::as_array)
        .ok_or_else(|| ApiError::invalid("tracks", "the set list: track folders in order"))?;
    if list.len() > MAX_SET {
        return Err(ApiError::invalid(
            "tracks",
            format!("a set list has at most {MAX_SET} tracks"),
        ));
    }
    let mut out: Vec<String> = Vec::with_capacity(list.len());
    for v in list {
        let f = v
            .as_str()
            .ok_or_else(|| ApiError::invalid("tracks", "each a track's folder name"))?;
        check_folder(f)?;
        if out.iter().any(|o| o == f) {
            return Err(ApiError::invalid(
                "tracks",
                format!("\"{f}\" is given twice"),
            ));
        }
        out.push(f.to_string());
    }
    Ok(out)
}

/// What a slide's "Start track" loads: the set list from `folder` on, or `folder` alone; of
/// the tracks after it, only those `playable` (the tracks the desk reads without an error: a
/// folder deleted or broken since would have the whole load refused).
fn set_from(set: &[String], folder: &str, playable: &[&str]) -> Vec<String> {
    match set.iter().position(|f| f == folder) {
        Some(i) => std::iter::once(folder.to_string())
            .chain(
                set[i + 1..]
                    .iter()
                    .filter(|f| playable.contains(&f.as_str()))
                    .cloned(),
            )
            .collect(),
        None => vec![folder.to_string()],
    }
}

/// Puts a stem written whole at `part` in place at `path`, once it is a WAV: one that isn't is
/// refused (`400`) and the stem it would replace stays. The part file is gone either way.
fn put_stem(part: &Path, path: &Path) -> Result<(), ApiError> {
    if !is_wav(part) {
        let _ = std::fs::remove_file(part);
        return Err(ApiError::invalid(
            "file",
            "not a WAV file: a track's stems are WAV files",
        ));
    }
    std::fs::rename(part, path).map_err(|e| {
        let _ = std::fs::remove_file(part);
        ApiError::new(
            ErrorCode::Internal,
            format!("the stem couldn't be written: {e}"),
        )
    })
}

/// The folders in the player's set list now (none while it isn't loaded).
pub(super) fn loaded_folders(state: &Value) -> Vec<String> {
    state["player"]["tracks"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|t| t["folder"].as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

/// Whether the player is loaded (its state isn't null).
pub(super) fn player_loaded(state: &Value) -> bool {
    !state["player"].is_null()
}

/// A track's folder name: 1 to 100 characters, no folders, not hidden, no control characters.
pub fn check_folder(name: &str) -> Result<(), ApiError> {
    check_plain(name, "track")
}

fn check_wav_name(name: &str) -> Result<(), ApiError> {
    check_plain(name, "file")?;
    if !name.to_ascii_lowercase().ends_with(".wav") {
        return Err(ApiError::invalid(
            "file",
            "a track's stems are WAV files (.wav)",
        ));
    }
    Ok(())
}

fn check_plain(name: &str, what: &str) -> Result<(), ApiError> {
    let bad = name.trim() != name
        || name.is_empty()
        || name.chars().count() > MAX_NAME
        || name.starts_with('.')
        || name.contains(['/', '\\', ':'])
        || name.chars().any(char::is_control);
    if bad {
        return Err(ApiError::invalid(
            what,
            format!("a {what} name is 1 to {MAX_NAME} characters, without / \\ : or a leading dot"),
        ));
    }
    Ok(())
}

/// Whether the file at `path` starts as a WAV (`RIFF`/`RF64`/`BW64` … `WAVE`).
fn is_wav(path: &Path) -> bool {
    use std::io::Read;
    let mut head = [0u8; 12];
    std::fs::File::open(path)
        .and_then(|mut f| f.read_exact(&mut head))
        .is_ok()
        && matches!(&head[0..4], b"RIFF" | b"RF64" | b"BW64")
        && &head[8..12] == b"WAVE"
}

/// The WAV files of a folder, sorted (none: no folder).
fn wav_files(dir: &Path) -> Vec<String> {
    let mut out: Vec<String> = std::fs::read_dir(dir)
        .map(|rd| {
            rd.flatten()
                .filter(|e| e.path().is_file())
                .map(|e| e.file_name().to_string_lossy().to_string())
                .filter(|n| !n.starts_with('.') && n.to_ascii_lowercase().ends_with(".wav"))
                .collect()
        })
        .unwrap_or_default();
    out.sort();
    out
}

/// The tracks folder's tracks: each folder with its WAVs and `track.json` (read here: the desk's
/// own list leaves the stems' files out), with what the desk read of it (`read`: its length,
/// each stem's channels, why it can't be played).
fn list(dir: &Path, read: &[Value]) -> Vec<CantorTrack> {
    let mut folders: Vec<String> = std::fs::read_dir(dir)
        .map(|rd| {
            rd.flatten()
                .filter(|e| e.path().is_dir())
                .map(|e| e.file_name().to_string_lossy().to_string())
                .filter(|n| !n.starts_with('.'))
                .collect()
        })
        .unwrap_or_default();
    folders.sort_by_key(|f| f.to_lowercase());
    folders
        .into_iter()
        .map(|folder| {
            let d = dir.join(&folder);
            let desk = read.iter().find(|t| t["folder"] == folder.as_str());
            track_of(&folder, &d, desk)
        })
        .collect()
}

fn track_of(folder: &str, dir: &Path, desk: Option<&Value>) -> CantorTrack {
    let files = wav_files(dir);
    let file = dir.join(TRACK_FILE);
    let described = file.is_file();
    let json: Option<TrackJson> = std::fs::read(&file)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok());
    let mut t = CantorTrack {
        folder: folder.to_string(),
        name: folder.to_string(),
        files,
        described,
        time_signature: [4, 4],
        ..Default::default()
    };
    if let Some(j) = &json {
        if let Some(n) = j.name.as_ref().filter(|n| !n.trim().is_empty()) {
            t.name = n.clone();
        }
        t.tempo_bpm = j.tempo_bpm;
        t.time_signature = j.time_signature.unwrap_or([4, 4]);
        t.count_in = if j.count_in.as_deref() == Some("own") {
            CantorCountIn::Own
        } else {
            CantorCountIn::Desk
        };
        t.stems = j
            .stems
            .iter()
            .map(|s| CantorTrackStem {
                file: s.file.clone(),
                role: s.role.trim().to_lowercase(),
                name: s.name.clone().unwrap_or_else(|| s.role.clone()),
                channels: 0,
            })
            .collect();
        t.sections = j
            .sections
            .iter()
            .map(|s| CantorTrackSection {
                name: s.name.clone(),
                at: s.at,
                kind: s.kind.clone(),
                color: s.color.clone(),
            })
            .collect();
    }
    if let Some(v) = desk {
        t.seconds = v["seconds"].as_f64().unwrap_or(0.0);
        if let Some(stems) = v["stems"].as_array() {
            for (i, s) in stems.iter().enumerate() {
                if let Some(mine) = t.stems.get_mut(i) {
                    mine.channels = s["channels"].as_u64().unwrap_or(0) as u16;
                }
            }
        }
        if let Some(e) = v["error"].as_str() {
            t.problem = Some(e.to_string());
        }
    }
    if !described {
        t.problem = Some(if t.files.is_empty() {
            "no WAV files yet".to_string()
        } else {
            "not described yet: give its tempo, time signature and stem roles".to_string()
        });
    } else if json.is_none() && t.problem.is_none() {
        t.problem = Some(format!("its {TRACK_FILE} can't be read"));
    }
    t
}

/// The `track.json` for what the operator entered (`files`: the folder's WAVs).
fn track_json(folder: &str, t: &PutCantorTrack, files: &[String]) -> Result<TrackJson, ApiError> {
    let name = t.name.trim();
    if name.chars().count() > MAX_NAME || name.chars().any(char::is_control) {
        return Err(ApiError::invalid(
            "name",
            format!("a track's name is one line of at most {MAX_NAME} characters"),
        ));
    }
    if let Some(bpm) = t.tempo_bpm
        && !(bpm.is_finite() && (20.0..=400.0).contains(&bpm))
    {
        return Err(ApiError::invalid(
            "tempoBpm",
            "the tempo is 20 to 400 beats a minute",
        ));
    }
    let [beats, note] = t.time_signature;
    if !(1..=16).contains(&beats) || ![1, 2, 4, 8, 16].contains(&note) {
        return Err(ApiError::invalid(
            "timeSignature",
            "the time signature is 1 to 16 beats of a 1, 2, 4, 8 or 16 note",
        ));
    }
    if t.stems.is_empty() || t.stems.len() > CANTOR_MAX_STEMS {
        return Err(ApiError::invalid(
            "stems",
            format!("a track has 1 to {CANTOR_MAX_STEMS} stems"),
        ));
    }
    let mut stems = Vec::with_capacity(t.stems.len());
    for s in &t.stems {
        if !files.contains(&s.file) {
            return Err(ApiError::invalid(
                "stems",
                format!("\"{}\" isn't a WAV file of \"{folder}\"", s.file),
            ));
        }
        if stems.iter().any(|x: &StemJson| x.file == s.file) {
            return Err(ApiError::invalid(
                "stems",
                format!("\"{}\" is given twice", s.file),
            ));
        }
        let role = s.role.trim().to_lowercase();
        if role.is_empty()
            || role.chars().count() > 32
            || !role
                .chars()
                .all(|c| c.is_alphanumeric() || c == ' ' || c == '-' || c == '_')
        {
            return Err(ApiError::invalid(
                "stems",
                format!(
                    "\"{}\"'s role is 1 to 32 letters, digits, spaces, - or _ (click, guide, drums…)",
                    s.file
                ),
            ));
        }
        let n = s.name.trim();
        stems.push(StemJson {
            file: s.file.clone(),
            role,
            name: (!n.is_empty()).then(|| n.chars().take(MAX_NAME).collect()),
        });
    }
    if t.sections.len() > CANTOR_MAX_SECTIONS {
        return Err(ApiError::invalid(
            "sections",
            format!("a track has at most {CANTOR_MAX_SECTIONS} sections"),
        ));
    }
    let mut sections = Vec::with_capacity(t.sections.len());
    for s in &t.sections {
        let n = s.name.trim();
        if n.is_empty() || n.chars().count() > 64 || !s.at.is_finite() || s.at < 0.0 {
            return Err(ApiError::invalid(
                "sections",
                "each section has a name (at most 64 characters) and a start of 0 or more seconds",
            ));
        }
        let color = s
            .color
            .as_deref()
            .filter(|c| !c.is_empty())
            .map(super::markers::check_color)
            .transpose()?;
        sections.push(SectionJson {
            name: n.to_string(),
            at: s.at,
            kind: s.kind.clone().filter(|k| !k.trim().is_empty()),
            color,
        });
    }
    sections.sort_by(|a, b| a.at.total_cmp(&b.at));
    Ok(TrackJson {
        name: Some(if name.is_empty() { folder } else { name }.to_string()),
        tempo_bpm: t.tempo_bpm,
        time_signature: Some(t.time_signature),
        count_in: Some(
            match t.count_in {
                CantorCountIn::Own => "own",
                CantorCountIn::Desk => "desk",
            }
            .into(),
        ),
        stems,
        sections,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(stems: &[(&str, &str)]) -> PutCantorTrack {
        PutCantorTrack {
            name: "Song A".into(),
            tempo_bpm: Some(120.0),
            time_signature: [4, 4],
            count_in: CantorCountIn::Desk,
            stems: stems
                .iter()
                .map(|(f, r)| CantorTrackStem {
                    file: (*f).into(),
                    role: (*r).into(),
                    ..Default::default()
                })
                .collect(),
            sections: vec![
                CantorTrackSection {
                    name: "Chorus".into(),
                    at: 16.0,
                    ..Default::default()
                },
                CantorTrackSection {
                    name: "Verse".into(),
                    at: 0.0,
                    color: Some("#FF0000".into()),
                    ..Default::default()
                },
            ],
        }
    }

    #[test]
    fn names_are_plain() {
        for ok in ["Song A", "Way Maker (Bb)", "Ünïcode"] {
            check_folder(ok).unwrap();
        }
        for bad in [
            "",
            " lead",
            "a/b",
            "..",
            ".hidden",
            "a\\b",
            "c:",
            "x\ny",
            &"x".repeat(101),
        ] {
            assert!(check_folder(bad).is_err(), "{bad:?}");
        }
        check_wav_name("Click.WAV").unwrap();
        assert!(check_wav_name("click.mp3").is_err());
    }

    #[test]
    fn the_track_description_is_written_as_idn_reads_it() {
        let files = vec!["bass.wav".to_string(), "click.wav".to_string()];
        let j = track_json(
            "Song A",
            &put(&[("click.wav", "Click"), ("bass.wav", "bass")]),
            &files,
        )
        .unwrap();
        let v = serde_json::to_value(&j).unwrap();
        assert_eq!(
            v,
            json!({
                "name": "Song A", "tempo_bpm": 120.0, "time_signature": [4, 4], "count_in": "desk",
                "stems": [{"file": "click.wav", "role": "click"}, {"file": "bass.wav", "role": "bass"}],
                "sections": [{"name": "Verse", "at": 0.0, "color": "#ff0000"}, {"name": "Chorus", "at": 16.0}],
            })
        );
        // A stem that isn't a WAV of the folder, given twice, a bad role; a bad tempo.
        assert!(track_json("S", &put(&[("keys.wav", "keys")]), &files).is_err());
        assert!(
            track_json(
                "S",
                &put(&[("click.wav", "click"), ("click.wav", "guide")]),
                &files
            )
            .is_err()
        );
        assert!(track_json("S", &put(&[("click.wav", "cl/ick")]), &files).is_err());
        assert!(track_json("S", &put(&[]), &files).is_err());
        let mut t = put(&[("click.wav", "click")]);
        t.tempo_bpm = Some(10.0);
        assert!(track_json("S", &t, &files).is_err());
        t.tempo_bpm = None;
        t.time_signature = [7, 3];
        assert!(track_json("S", &t, &files).is_err());
        t.time_signature = [6, 8];
        t.name = "  ".into();
        assert_eq!(
            track_json("S", &t, &files).unwrap().name.as_deref(),
            Some("S")
        );
    }

    #[test]
    fn a_folder_is_listed_with_what_the_desk_read() {
        let dir = std::env::temp_dir().join(format!("vesper-tracks-{}", std::process::id()));
        let song = dir.join("Song A");
        std::fs::create_dir_all(&song).unwrap();
        std::fs::write(song.join("click.wav"), b"RIFF\0\0\0\0WAVEfmt ").unwrap();
        std::fs::write(song.join("bass.wav"), b"RIFF\0\0\0\0WAVEfmt ").unwrap();
        std::fs::write(song.join("notes.txt"), b"x").unwrap();
        std::fs::create_dir_all(dir.join("New one")).unwrap();
        std::fs::write(dir.join("New one").join("a.wav"), b"x").unwrap();
        let files = wav_files(&song);
        let j = track_json(
            "Song A",
            &put(&[("click.wav", "click"), ("bass.wav", "bass")]),
            &files,
        )
        .unwrap();
        std::fs::write(song.join(TRACK_FILE), serde_json::to_vec(&j).unwrap()).unwrap();
        let read = vec![json!({
            "folder": "Song A", "seconds": 8.0, "count_in": "desk",
            "stems": [{"channels": 1, "role": "click"}, {"channels": 2, "role": "bass"}],
        })];
        let l = list(&dir, &read);
        assert_eq!(l.len(), 2);
        let new = &l[0];
        assert_eq!((new.folder.as_str(), new.described), ("New one", false));
        assert!(new.problem.as_deref().unwrap().contains("not described"));
        let a = &l[1];
        assert_eq!(a.files, ["bass.wav", "click.wav"]);
        assert!(a.described && a.problem.is_none(), "{a:?}");
        assert_eq!(a.seconds, 8.0);
        assert_eq!(a.stems[1].channels, 2);
        assert_eq!(a.sections[0].name, "Verse");
        assert!(is_wav(&song.join("click.wav")));
        assert!(!is_wav(&song.join("notes.txt")));
        std::fs::remove_dir_all(&dir).unwrap();

        let set: Vec<String> = vec!["a".into(), "b".into(), "c".into(), "d".into()];
        assert_eq!(set_from(&set, "b", &["a", "b", "c", "d"]), ["b", "c", "d"]);
        // Tracks gone or unplayable since are left out.
        assert_eq!(set_from(&set, "b", &["b", "d"]), ["b", "d"]);
        assert_eq!(set_from(&set, "b", &[]), ["b"]);
        assert_eq!(set_from(&["a".into()], "z", &["a", "z"]), ["z"]);
        assert_eq!(
            set_list_body(&json!({"tracks": ["A", "B"]})).unwrap(),
            ["A", "B"]
        );
        assert!(set_list_body(&json!({"tracks": ["A", "A"]})).is_err());
        assert!(set_list_body(&json!({"tracks": ["../x"]})).is_err());
        assert!(set_list_body(&json!({})).is_err());
    }

    #[test]
    fn a_stem_that_isnt_a_wav_leaves_the_one_it_would_replace() {
        let dir = std::env::temp_dir().join(format!("vesper-stems-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (stem, part) = (dir.join("click.wav"), dir.join(".click.wav.part"));
        let good = b"RIFF\0\0\0\0WAVEfmt good".to_vec();
        std::fs::write(&stem, &good).unwrap();
        // Not a WAV: refused, the good stem kept, the part file gone.
        std::fs::write(&part, b"not a wave file at all").unwrap();
        let e = put_stem(&part, &stem).unwrap_err();
        assert!(e.message.contains("not a WAV"), "{}", e.message);
        assert_eq!(std::fs::read(&stem).unwrap(), good);
        assert!(!part.exists());
        // A WAV: put in place.
        let new = b"RIFF\0\0\0\0WAVEfmt new!".to_vec();
        std::fs::write(&part, &new).unwrap();
        put_stem(&part, &stem).unwrap();
        assert_eq!(std::fs::read(&stem).unwrap(), new);
        assert!(!part.exists());
        // A rename that fails (no such folder): the part file is gone too.
        std::fs::write(&part, &new).unwrap();
        assert!(put_stem(&part, &dir.join("gone").join("click.wav")).is_err());
        assert!(!part.exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
