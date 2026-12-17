//! Cantor Live's markers (lane CANTOR-LIVE-3, L7): places named in a multitrack recording, kept
//! by IDN's desk (`markers.json` beside the recording, and each track WAV's cue chunks, which
//! other audio editors show).
//!
//! - **By hand:** `POST /cantor/markers` drops one in the recording being made, at now less the
//!   press's delay (`agoMs`; IDN's `record_marker`), by the PC's or user's name; a name and a
//!   colour may come with it or be given after. Any recording's markers are added at a place,
//!   renamed, recoloured, moved and deleted (`/cantor/recordings/{name}/markers…`: IDN's
//!   `marker_add`, `marker_set`, `marker_delete`).
//! - **By themselves** ([`Cantor::show_cue`], while the desk records and the status's
//!   `autoMarkers` is on; admins turn it off with Vesper's `auto_markers {on}`): when the screens
//!   show another presentation, "Song: <title>" (`kind` `song`), "Scripture: <title>"
//!   (`scripture`) or "Presentation: <title>" (`presentation`); and when it was triggered from a
//!   playlist item under another header than the last one ("Worship", "Sermon"), "Section:
//!   <header>" (`section`) first. Placed where the cue was (`ago_ms` the time between the cue and
//!   the call), `by` "Vesper", `data` the presentation's and the playlist item's ids. The
//!   titles are the church's own data: they stay in the recording on this server (IDN never
//!   syncs recordings between campuses).

use super::*;
use idn_library::server::LibraryServer;
use idn_mixer::record::markers::{Marker, MarkerFields};
use protocol::{
    CANTOR_MAX_MARKER_NAME, CantorMarker, CantorMarkerChange, CantorRecordings, PostCantorMarker,
};

/// Who the automatic markers are by.
pub const AUTO_BY: &str = "Vesper";

/// The longest a press's delay is taken (ms).
const MAX_AGO_MS: u64 = 10_000;

/// A cue of the show, for the automatic markers: a presentation on the screens, and the
/// playlist header it was triggered under (if any).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ShowCue {
    /// The presentation's id.
    pub presentation: String,
    /// Its title.
    pub title: String,
    /// `song`, `scripture` or `presentation`.
    pub kind: &'static str,
    /// The playlist item it was triggered from (its id).
    pub item: Option<String>,
    /// The header above that item in its playlist ("Sermon").
    pub section: Option<String>,
}

/// What the automatic markers last marked, in which recording.
#[derive(Clone, Debug, Default)]
pub(super) struct LastCue {
    recording: String,
    presentation: String,
    section: Option<String>,
    /// When the cue taken last happened (each cue runs on a blocking thread of its own, so a
    /// later one may come first).
    at: Option<Instant>,
}

impl LastCue {
    /// Takes cue `cue` (which happened at `at`) in recording `recording`: whether it is another
    /// presentation, and the section it starts (if another); `None` for a cue older than the
    /// one taken last (it came late: the screens moved on, and taking it would leave the
    /// markers' memory behind them).
    fn take(
        &mut self,
        recording: &str,
        cue: &ShowCue,
        at: Instant,
    ) -> Option<(bool, Option<String>)> {
        if self.recording != recording {
            *self = LastCue {
                recording: recording.to_string(),
                ..Default::default()
            };
        }
        if self.at.is_some_and(|t| t > at) {
            return None;
        }
        self.at = Some(at);
        let section = cue
            .section
            .as_ref()
            .filter(|s| self.section.as_ref() != Some(*s))
            .cloned();
        let song = self.presentation != cue.presentation;
        self.presentation = cue.presentation.clone();
        if cue.section.is_some() {
            self.section = cue.section.clone();
        }
        Some((song, section))
    }
}

impl Cantor {
    /// A marker in the recording being made, now (less `ago_ms`), by `by`. `409` while the desk
    /// doesn't record.
    pub fn marker_now(&self, req: &PostCantorMarker, by: &str) -> Result<CantorMarker, ApiError> {
        let desk = self.desk()?;
        let fields = MarkerFields {
            name: req.name.as_deref().map(check_name).transpose()?,
            color: req.color.as_deref().map(check_color).transpose()?,
            kind: None,
            data: None,
        };
        if !recordings::is_recording(&desk.console.state()) {
            return Err(ApiError::new(
                ErrorCode::Conflict,
                "the desk isn't recording: a marker goes in a recording being made",
            ));
        }
        let ago = req.ago_ms.map(|a| u64::from(a).min(MAX_AGO_MS));
        let m = desk
            .console
            .record_marker(fields, ago, Some(by))
            .map_err(|e| ApiError::new(ErrorCode::Conflict, e))?;
        drop(desk);
        self.publish();
        Ok(marker_of(&m))
    }

    /// A marker added to recording `name` at `change.at` seconds, by `by`.
    pub fn marker_add(
        &self,
        lib: Option<&LibraryServer>,
        name: &str,
        change: &CantorMarkerChange,
        by: &str,
    ) -> Result<CantorRecordings, ApiError> {
        let at = check_at(change.at.ok_or_else(|| {
            ApiError::invalid("at", "a marker's place in the recording, seconds")
        })?)?;
        let fields = fields_of(change)?;
        {
            let desk = self.desk()?;
            recordings::find_recording(&desk.console, name)?;
            desk.console
                .marker_add(name, at, fields, Some(by))
                .map_err(|e| ApiError::invalid("at", e))?;
        }
        self.publish();
        Ok(self.recordings(lib))
    }

    /// Marker `id` of recording `name` changed: what `change` gives.
    pub fn marker_change(
        &self,
        lib: Option<&LibraryServer>,
        name: &str,
        id: u32,
        change: &CantorMarkerChange,
    ) -> Result<CantorRecordings, ApiError> {
        let at = change.at.map(check_at).transpose()?;
        let fields = fields_of(change)?;
        {
            let desk = self.desk()?;
            recordings::find_recording(&desk.console, name)?;
            known_marker(&desk.console, name, id)?;
            desk.console
                .marker_set(name, id, fields, at)
                .map_err(|e| ApiError::invalid("marker", e))?;
        }
        self.publish();
        Ok(self.recordings(lib))
    }

    /// Marker `id` of recording `name` deleted.
    pub fn marker_delete(
        &self,
        lib: Option<&LibraryServer>,
        name: &str,
        id: u32,
    ) -> Result<CantorRecordings, ApiError> {
        {
            let desk = self.desk()?;
            recordings::find_recording(&desk.console, name)?;
            known_marker(&desk.console, name, id)?;
            desk.console
                .marker_delete(name, id)
                .map_err(|e| ApiError::new(ErrorCode::Conflict, e))?;
        }
        self.publish();
        Ok(self.recordings(lib))
    }

    /// Whether a show cue may give a marker now: the automatic markers are on and the desk
    /// runs (cheap: the caller's filter before [`Cantor::show_cue`]).
    pub fn auto_markers_wanted(&self) -> bool {
        let inner = lock(&self.inner);
        inner.doc.enabled && !inner.doc.auto_markers_off && inner.desk.is_some()
    }

    /// The show's cue `cue`, which happened at `at`: the automatic markers it gives in the
    /// recording being made (none while the desk doesn't record, the setting is off, or the
    /// presentation and section are the ones marked last in this recording). Blocking (call it
    /// off the async threads).
    pub fn show_cue(&self, cue: &ShowCue, at: Instant) {
        if !self.auto_markers_wanted() {
            return;
        }
        let Ok(desk) = self.desk() else { return };
        let state = desk.console.state();
        let Some(recording) = state["record"]["folder"].as_str().map(str::to_string) else {
            return;
        };
        let Some((song, section)) = lock(&self.last_cue).take(&recording, cue, at) else {
            return;
        };
        // Counted once for both markers: counted again for the second, the time placing the
        // first took (on the wall clock) can be more than the recording moved on meanwhile (a
        // loaded machine), and the song's marker would land before its section's.
        let since = Some((at.elapsed().as_millis() as u64).min(MAX_AGO_MS));
        let ago = || since;
        let data = json!({"presentation": cue.presentation, "playlistItem": cue.item});
        let mut placed = false;
        if let Some(s) = section {
            let f = MarkerFields {
                name: Some(clip(&format!("Section: {s}"))),
                color: None,
                kind: Some("section".into()),
                data: Some(data.clone()),
            };
            match desk.console.record_marker(f, ago(), Some(AUTO_BY)) {
                Ok(_) => placed = true,
                Err(e) => tracing::info!("Cantor: no section marker: {e}"),
            }
        }
        if song {
            let label = match cue.kind {
                "song" => "Song",
                "scripture" => "Scripture",
                _ => "Presentation",
            };
            let f = MarkerFields {
                name: Some(clip(&format!("{label}: {}", cue.title.trim()))),
                color: None,
                kind: Some(cue.kind.into()),
                data: Some(data),
            };
            match desk.console.record_marker(f, ago(), Some(AUTO_BY)) {
                Ok(_) => placed = true,
                Err(e) => tracing::info!("Cantor: no marker for the presentation: {e}"),
            }
        }
        drop(desk);
        if placed {
            self.publish();
        }
    }
}

/// The show cue for a presentation that went live on the slide layer: its title and kind, and
/// the header above the playlist item it came from. `None`: the presentation isn't there.
pub fn cue_of(
    data: &crate::data::ShowData,
    presentation: model::PresentationId,
    playlist: Option<&protocol::PlaylistContext>,
) -> Option<ShowCue> {
    let p = data.content.presentation(presentation)?;
    let kind = match p.kind() {
        model::PresentationKind::Song => "song",
        model::PresentationKind::Scripture => "scripture",
        _ => "presentation",
    };
    let section = playlist.and_then(|ctx| {
        let items = crate::show::playlist_items(data, ctx.playlist).ok()?;
        header_above(items, ctx.item)
    });
    Some(ShowCue {
        presentation: presentation.0.to_string(),
        title: p.name.clone(),
        kind,
        item: playlist.map(|c| c.item.0.to_string()),
        section,
    })
}

/// The name of the header nearest above item `item` in a playlist's items (none: no header
/// above it, or a header with no name).
pub fn header_above(items: &[model::PlaylistItem], item: model::PlaylistItemId) -> Option<String> {
    let i = items.iter().position(|x| x.id == item)?;
    items[..i].iter().rev().find_map(|x| match &x.kind {
        model::PlaylistItemKind::Header { name, .. } => {
            Some(name.trim().to_string()).filter(|n| !n.is_empty())
        }
        _ => None,
    })
}

/// A marker as the app reads it.
pub fn marker_of(m: &Marker) -> CantorMarker {
    CantorMarker {
        id: m.id,
        at: m.at_s,
        name: m.name.clone(),
        color: m.color.clone(),
        kind: m.kind.clone(),
        by: m.by.clone(),
    }
}

/// The markers in a recording's JSON as the desk lists it (`markers`), in order.
pub fn markers_in(v: &Value) -> Vec<CantorMarker> {
    let mut out: Vec<CantorMarker> = v
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|m| serde_json::from_value::<Marker>(m.clone()).ok())
                .map(|m| marker_of(&m))
                .collect()
        })
        .unwrap_or_default();
    out.sort_by(|a, b| a.at.total_cmp(&b.at).then(a.id.cmp(&b.id)));
    out
}

/// `404` when recording `name` has no marker `id`.
fn known_marker(c: &Console, name: &str, id: u32) -> Result<(), ApiError> {
    let ms = c
        .markers(name)
        .map_err(|e| ApiError::new(ErrorCode::NotFound, e))?;
    if ms.iter().any(|m| m.id == id) {
        Ok(())
    } else {
        Err(ApiError::new(
            ErrorCode::NotFound,
            format!("\"{name}\" has no marker {id}"),
        ))
    }
}

fn fields_of(change: &CantorMarkerChange) -> Result<MarkerFields, ApiError> {
    Ok(MarkerFields {
        name: change.name.as_deref().map(check_name).transpose()?,
        color: change
            .color
            .as_deref()
            .map(|c| {
                if c.is_empty() {
                    Ok(String::new())
                } else {
                    check_color(c)
                }
            })
            .transpose()?,
        kind: None,
        data: None,
    })
}

/// A marker's name, trimmed, at most [`CANTOR_MAX_MARKER_NAME`] characters (empty: "Marker N").
pub fn check_name(n: &str) -> Result<String, ApiError> {
    let n = n.trim();
    if n.chars().count() > CANTOR_MAX_MARKER_NAME {
        return Err(ApiError::invalid(
            "name",
            format!("a marker's name is at most {CANTOR_MAX_MARKER_NAME} characters"),
        ));
    }
    if n.chars().any(char::is_control) {
        return Err(ApiError::invalid("name", "a marker's name is one line"));
    }
    Ok(n.to_string())
}

/// A colour as `#rrggbb` (lower case).
pub fn check_color(c: &str) -> Result<String, ApiError> {
    let c = c.trim();
    let ok = c.len() == 7 && c.starts_with('#') && c[1..].chars().all(|x| x.is_ascii_hexdigit());
    if ok {
        Ok(c.to_ascii_lowercase())
    } else {
        Err(ApiError::invalid("color", "a colour is #rrggbb"))
    }
}

fn check_at(at: f64) -> Result<f64, ApiError> {
    if at.is_finite() && at >= 0.0 {
        Ok(at)
    } else {
        Err(ApiError::invalid(
            "at",
            "a marker's place is 0 or more seconds",
        ))
    }
}

/// A name cut to [`CANTOR_MAX_MARKER_NAME`] characters.
fn clip(s: &str) -> String {
    s.chars().take(CANTOR_MAX_MARKER_NAME).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use model::{PlaylistItem, PlaylistItemKind};

    #[test]
    fn names_colours_and_places_are_checked() {
        assert_eq!(check_name("  Chorus 2 ").unwrap(), "Chorus 2");
        assert_eq!(check_name("").unwrap(), "");
        assert!(check_name(&"x".repeat(121)).is_err());
        assert!(check_name("a\nb").is_err());
        assert_eq!(check_color("#A0b1C2").unwrap(), "#a0b1c2");
        for bad in ["red", "#12345", "#1234567", "12345678", "#gg0000"] {
            assert!(check_color(bad).is_err(), "{bad}");
        }
        assert!(check_at(-0.1).is_err() && check_at(f64::NAN).is_err());
        assert_eq!(check_at(0.0).unwrap(), 0.0);
        assert_eq!(clip(&"é".repeat(200)).chars().count(), 120);
        // An empty colour clears it (IDN's marker_set).
        let f = fields_of(&CantorMarkerChange {
            color: Some(String::new()),
            ..Default::default()
        })
        .unwrap();
        assert_eq!(f.color.as_deref(), Some(""));
        assert!(f.name.is_none());
    }

    #[test]
    fn a_cue_that_comes_late_is_left_out() {
        let cue = |p: &str, section: Option<&str>| ShowCue {
            presentation: p.into(),
            title: p.into(),
            kind: "song",
            item: None,
            section: section.map(str::to_string),
        };
        let t0 = Instant::now();
        let (t1, t2) = (
            t0 + Duration::from_millis(10),
            t0 + Duration::from_millis(20),
        );
        let mut last = LastCue::default();
        assert_eq!(
            last.take("Sunday", &cue("A", Some("Worship")), t0),
            Some((true, Some("Worship".into())))
        );
        // B's thread ran before A2's (shown before it): A2 is left out, B stays the last.
        assert_eq!(last.take("Sunday", &cue("B", None), t2), Some((true, None)));
        assert_eq!(last.take("Sunday", &cue("A2", Some("Sermon")), t1), None);
        assert_eq!(
            last.take("Sunday", &cue("B", Some("Worship")), t2),
            Some((false, None))
        );
        // Another recording starts afresh, whatever its cues' times.
        assert_eq!(last.take("Monday", &cue("B", None), t0), Some((true, None)));
    }

    #[test]
    fn the_desks_markers_are_read_in_order() {
        let v = json!([
            {"id": 3, "at_s": 2.5, "at_samples": 120000, "name": "Marker 3", "color": null,
             "kind": null, "data": null, "by": "op"},
            {"id": 1, "at_s": 1.0, "at_samples": 48000, "name": "Song: A", "color": "#00ff00",
             "kind": "song", "data": {"p": 1}, "by": "Vesper"},
            {"nonsense": true},
        ]);
        let m = markers_in(&v);
        assert_eq!(m.iter().map(|m| m.id).collect::<Vec<_>>(), [1, 3]);
        assert_eq!(m[0].kind.as_deref(), Some("song"));
        assert_eq!(m[0].at, 1.0);
        assert_eq!(m[1].by.as_deref(), Some("op"));
        assert!(markers_in(&Value::Null).is_empty());
    }

    #[test]
    fn a_playlist_items_section_is_the_header_above_it() {
        let header = |n: &str| {
            PlaylistItem::new(PlaylistItemKind::Header {
                name: n.into(),
                color: None,
            })
        };
        let item = || PlaylistItem::new(PlaylistItemKind::Placeholder);
        let items = vec![
            item(),
            header("Worship"),
            item(),
            item(),
            header("  "),
            item(),
            header("Sermon"),
            item(),
        ];
        assert_eq!(header_above(&items, items[0].id), None);
        assert_eq!(
            header_above(&items, items[3].id).as_deref(),
            Some("Worship")
        );
        // A header with no name: the one above it counts.
        assert_eq!(
            header_above(&items, items[5].id).as_deref(),
            Some("Worship")
        );
        assert_eq!(header_above(&items, items[7].id).as_deref(), Some("Sermon"));
        assert_eq!(header_above(&items, model::PlaylistItemId::new()), None);
    }
}
