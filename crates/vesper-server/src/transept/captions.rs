//! Transept's **captions**: lines into the stream's and the recordings' video as CEA-608
//! closed captions, drawn in the picture as a band over every scene, or both.
//!
//! - **Kept** in `machine/transept.json` with the rest ([`super::SETTINGS_FILE`]): the setup
//!   (admins: the mode, the source, the roll-up lines shown in the picture, the quiet seconds
//!   before they clear) and whether an operator turned them on.
//! - **Lines** come from Vesper's live captions (their final lines, the transcription the
//!   screens show: [`crate::captions::Hub::line`] hands each one to
//!   [`Transept::vesper_caption`]; drafts never, closed captions can't take a line back) unless
//!   the source is `manual`, and from operators typing one ([`Transept::type_caption`]),
//!   whatever the source. Nothing goes out while they are off, the mode is `off` or the
//!   engine isn't running.
//! - **Closed captions:** the engine's `caption` (CEA-608 roll-up, two rows, about 15
//!   characters a second) and `captions` (on, and its own clearing after the quiet seconds).
//!   The engine puts them on the program's frames (`TappedFrame::captions`); the program's
//!   gateway, fed by [`Transept::tap`]`(Feed::Program)` (`transept_streams`), puts them in the
//!   video it encodes (A/53 in the H.264 stream) for every live destination and the program's
//!   recording alike. ISO recordings are a camera's own picture and carry none.
//! - **In the picture:** an engine title input (`Source::Title`, not one of the library's
//!   inputs) drawn as a band of the last lines at the bottom of the frame, and a global layer
//!   of it ([`CAPTIONS_GLOBAL`]) sent on top of every scene with the library's global layers
//!   (the library's `items_for`), shown while captions are on. Made at each engine start while
//!   the mode draws in the picture, and when the setup changes.
//! - **Clearing:** after the quiet seconds with no new line the lines leave the picture and
//!   the status (a thread that lives while a clear is due); the last line stays in the status.

use super::*;
use idn_switcher::title;
use protocol::{
    TRANSEPT_CAPTION_CLEAR_MAX_S, TRANSEPT_CAPTION_LINES_MAX, TRANSEPT_CAPTION_TEXT_MAX,
    TranseptCaptions, TranseptCaptionsMode, TranseptCaptionsSource, TranseptCaptionsStatus,
};
use std::collections::VecDeque;

/// The global layer that shows captions in the picture (below [`GLOBAL_LAYER_BASE`], far above
/// the library's numbers, which count up from 1).
pub const CAPTIONS_GLOBAL: u32 = GLOBAL_LAYER_BASE - 1;

/// The engine input's label.
const TITLE_LABEL: &str = "Captions";

/// The captions now (in memory only).
#[derive(Debug, Default)]
pub(super) struct CaptionsLive {
    /// The lines on now, oldest first.
    lines: VecDeque<String>,
    last_line: Option<String>,
    /// When the lines clear (`None`: nothing due).
    clear_at: Option<Instant>,
    /// The clearing thread runs.
    clearing: bool,
    /// The title input on the running engine: (its generation, the input).
    title: Option<(u64, u32)>,
    problem: Option<String>,
}

impl Transept {
    /// The captions' status.
    pub fn captions_status(&self) -> TranseptCaptionsStatus {
        status_of_captions(&lock(&self.inner))
    }

    /// Sets the captions up (admins; blocking): kept, and applied to the running engine.
    pub fn set_captions(&self, put: TranseptCaptions) -> Result<TranseptCaptionsStatus, ApiError> {
        let put = checked(put)?;
        let _c = lock(&self.config);
        let mut doc = lock(&self.inner).doc.clone();
        doc.captions = put;
        self.save(&doc)?;
        let engine = {
            let mut inner = lock(&self.inner);
            inner.doc = doc;
            let n = usize::from(inner.doc.captions.lines);
            while inner.captions.lines.len() > n {
                inner.captions.lines.pop_front();
            }
            if !inner.doc.captions.mode.picture() || !inner.doc.captions_on {
                inner.captions.lines.clear();
            }
            inner.engine.clone()
        };
        if let Some(engine) = engine {
            self.attach_captions(&engine);
            self.resend_all(&engine);
            self.draw_captions(&engine);
            self.refresh_multiview();
        }
        self.publish();
        Ok(self.captions_status())
    }

    /// Turns captions on or off (operators; blocking): `409` turning them on while they aren't
    /// set up (mode `off`). Kept across restarts.
    pub fn set_captions_on(&self, on: bool) -> Result<TranseptCaptionsStatus, ApiError> {
        let _c = lock(&self.config);
        let mut doc = lock(&self.inner).doc.clone();
        if on && doc.captions.mode == TranseptCaptionsMode::Off {
            return Err(not_set_up());
        }
        doc.captions_on = on;
        self.save(&doc)?;
        let engine = {
            let mut inner = lock(&self.inner);
            inner.doc = doc;
            if !on {
                inner.captions.lines.clear();
                inner.captions.clear_at = None;
            }
            inner.engine.clone()
        };
        if let Some(engine) = engine {
            self.engine_captions(&engine);
            if !on {
                self.draw_captions(&engine);
            }
            if lock(&self.inner).doc.captions.mode.picture()
                && let Err(e) = engine.sw.global_layer_visible(CAPTIONS_GLOBAL, on)
            {
                tracing::warn!("Transept: showing the captions' layer: {e}");
            }
        }
        self.publish();
        Ok(self.captions_status())
    }

    /// A line an operator typed (blocking): `400` empty, too long or with control characters,
    /// `409` captions off, not set up or Transept not running. Taken whatever the source.
    pub fn type_caption(&self, text: &str) -> Result<TranseptCaptionsStatus, ApiError> {
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        let len = text.chars().count();
        if len == 0 || len > TRANSEPT_CAPTION_TEXT_MAX || text.chars().any(char::is_control) {
            return Err(ApiError::invalid(
                "text",
                format!(
                    "a caption is 1–{TRANSEPT_CAPTION_TEXT_MAX} characters, without control characters"
                ),
            ));
        }
        {
            let inner = lock(&self.inner);
            if inner.doc.captions.mode == TranseptCaptionsMode::Off {
                return Err(not_set_up());
            }
            if !inner.doc.captions_on {
                return Err(ApiError::new(
                    ErrorCode::Conflict,
                    "captions are off: turn them on first",
                ));
            }
            if inner.engine.is_none() {
                return Err(off());
            }
        }
        self.caption_line(&text);
        Ok(self.captions_status())
    }

    /// A final line of Vesper's live captions: sent when captions are on and take Vesper's
    /// lines, else dropped. Never blocks on a change under way (no config lock).
    pub fn vesper_caption(&self, text: &str) {
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        if text.is_empty() {
            return;
        }
        {
            let inner = lock(&self.inner);
            let c = &inner.doc.captions;
            if c.mode == TranseptCaptionsMode::Off
                || c.source != TranseptCaptionsSource::Vesper
                || !inner.doc.captions_on
                || inner.engine.is_none()
            {
                return;
            }
        }
        self.caption_line(&text);
    }

    /// Sends a line: the closed captions, the picture's lines, the status.
    fn caption_line(&self, text: &str) {
        let (engine, closed, picture) = {
            let mut inner = lock(&self.inner);
            let Some(engine) = inner.engine.clone() else {
                return;
            };
            let c = inner.doc.captions.clone();
            let live = &mut inner.captions;
            live.last_line = Some(text.to_string());
            if c.mode.picture() {
                live.lines.push_back(text.to_string());
                while live.lines.len() > usize::from(c.lines.max(1)) {
                    live.lines.pop_front();
                }
            }
            live.clear_at = (c.clear_after_s > 0)
                .then(|| Instant::now() + Duration::from_secs(u64::from(c.clear_after_s)));
            (engine, c.mode.closed(), c.mode.picture())
        };
        if closed && let Err(e) = engine.sw.caption(text) {
            tracing::warn!("Transept: a closed caption: {e}");
        }
        if picture {
            self.draw_captions(&engine);
        }
        self.clear_later();
        self.publish();
    }

    /// Starts the clearing thread when a clear is due and none runs.
    fn clear_later(&self) {
        let Some(me) = self.weak.get().cloned() else {
            return;
        };
        {
            let mut inner = lock(&self.inner);
            if inner.captions.clearing || inner.captions.clear_at.is_none() {
                return;
            }
            inner.captions.clearing = true;
        }
        let spawned = std::thread::Builder::new()
            .name("transept-captions".into())
            .spawn(move || clearing(&me));
        if let Err(e) = spawned {
            tracing::warn!("Transept: no thread to clear the captions: {e}");
            lock(&self.inner).captions.clearing = false;
        }
    }

    /// The engine's closed captions on or off, with the quiet seconds (at a start and when
    /// the setup or the switch changes).
    fn engine_captions(&self, engine: &Engine) {
        let (on, clear) = {
            let inner = lock(&self.inner);
            let c = &inner.doc.captions;
            (
                inner.doc.captions_on && c.mode.closed(),
                f64::from(c.clear_after_s),
            )
        };
        engine.sw.captions(Some(on), Some(clear));
    }

    /// Makes (or removes) the title input and the global layer of captions in the picture on
    /// a running engine as the setup says, and sets the closed captions. The scenes' layers
    /// are sent by the caller (`resend_all`, or the start's `attach_library`).
    pub(super) fn attach_captions(&self, engine: &Engine) {
        self.engine_captions(engine);
        let (picture, on, title) = {
            let inner = lock(&self.inner);
            (
                inner.doc.captions.mode.picture(),
                inner.doc.captions_on,
                inner
                    .captions
                    .title
                    .filter(|(g, _)| *g == engine.generation)
                    .map(|(_, n)| n),
            )
        };
        match (picture, title) {
            (true, Some(_)) | (false, None) => {}
            (true, None) => {
                let n = match engine.sw.add_input(TITLE_LABEL, Source::Title) {
                    Ok(n) => n,
                    Err(e) => {
                        let why = format!("the engine didn't take the captions' title: {e}");
                        tracing::warn!("Transept: {why}");
                        lock(&self.inner).captions.problem = Some(why);
                        return;
                    }
                };
                let def = scene::Item {
                    id: CAPTIONS_GLOBAL,
                    name: TITLE_LABEL.into(),
                    visible: on,
                    ..full_frame(ItemSource::Input(n))
                };
                let problem = engine
                    .sw
                    .set_global_layer(def, false)
                    .err()
                    .map(|e| format!("the engine didn't take the captions' layer: {e}"));
                if let Some(p) = &problem {
                    tracing::warn!("Transept: {p}");
                }
                let mut inner = lock(&self.inner);
                inner.captions.title = Some((engine.generation, n));
                inner.captions.problem = problem;
            }
            (false, Some(n)) => {
                if let Err(e) = engine.sw.remove_global_layer(CAPTIONS_GLOBAL) {
                    tracing::warn!("Transept: removing the captions' layer: {e}");
                }
                if let Err(e) = engine.sw.remove_input(n) {
                    tracing::warn!("Transept: removing the captions' title: {e}");
                }
                let mut inner = lock(&self.inner);
                inner.captions.title = None;
                inner.captions.problem = None;
            }
        }
    }

    /// Draws the lines on now into the captions' title (when it is on the engine).
    fn draw_captions(&self, engine: &Engine) {
        let (n, lines) = {
            let inner = lock(&self.inner);
            let Some(n) = inner
                .captions
                .title
                .filter(|(g, _)| *g == engine.generation)
                .map(|(_, n)| n)
            else {
                return;
            };
            (n, inner.captions.lines.iter().cloned().collect::<Vec<_>>())
        };
        if let Err(e) = engine.sw.set_title(n, band(&lines)) {
            tracing::warn!("Transept: drawing the captions: {e}");
        }
    }

    /// The captions' copy in a scene's layers (on top), while they are drawn in the picture.
    pub(super) fn captions_item(&self, engine: &Engine) -> Option<scene::Item> {
        let inner = lock(&self.inner);
        let (_, n) = inner
            .captions
            .title
            .filter(|(g, _)| *g == engine.generation)?;
        Some(scene::Item {
            id: GLOBAL_LAYER_BASE + CAPTIONS_GLOBAL,
            global: Some(CAPTIONS_GLOBAL),
            name: TITLE_LABEL.into(),
            visible: inner.doc.captions_on,
            ..full_frame(ItemSource::Input(n))
        })
    }

    /// Clears the lines when their time came (the clearing thread): when the next clear is
    /// due, if one still is.
    fn clear_due(&self) -> Option<Instant> {
        let engine = {
            let mut inner = lock(&self.inner);
            match inner.captions.clear_at {
                Some(at) if at > Instant::now() => return Some(at),
                None => {
                    inner.captions.clearing = false;
                    return None;
                }
                Some(_) => {}
            }
            inner.captions.clear_at = None;
            inner.captions.clearing = false;
            inner.captions.lines.clear();
            inner.engine.clone()
        };
        if let Some(engine) = engine {
            self.draw_captions(&engine);
        }
        self.publish();
        None
    }
}

/// The clearing thread: sleeps until the lines' clear is due (a new line puts it later),
/// then clears them and ends.
fn clearing(me: &Weak<Transept>) {
    loop {
        let Some(t) = me.upgrade() else { return };
        let Some(at) = t.clear_due() else { return };
        drop(t);
        std::thread::sleep(at.saturating_duration_since(Instant::now()));
    }
}

/// Engine start: the captions' title belongs to the engine before (it ended with it).
pub(super) fn engine_started(inner: &mut Inner) {
    let live = &mut inner.captions;
    live.title = None;
    live.problem = None;
    live.lines.clear();
    live.clear_at = None;
}

pub(super) fn status_of_captions(inner: &Inner) -> TranseptCaptionsStatus {
    TranseptCaptionsStatus {
        settings: inner.doc.captions.clone(),
        on: inner.doc.captions_on,
        lines: if inner.engine.is_some() && inner.doc.captions_on {
            inner.captions.lines.iter().cloned().collect()
        } else {
            Vec::new()
        },
        last_line: inner.captions.last_line.clone(),
        problem: inner.captions.problem.clone(),
    }
}

/// The setup, checked: `400` on `lines` or `clearAfterS`.
fn checked(c: TranseptCaptions) -> Result<TranseptCaptions, ApiError> {
    if !(1..=TRANSEPT_CAPTION_LINES_MAX).contains(&c.lines) {
        return Err(ApiError::invalid(
            "lines",
            format!("1–{TRANSEPT_CAPTION_LINES_MAX} lines"),
        ));
    }
    if c.clear_after_s > TRANSEPT_CAPTION_CLEAR_MAX_S {
        return Err(ApiError::invalid(
            "clearAfterS",
            format!("0–{TRANSEPT_CAPTION_CLEAR_MAX_S} seconds (0: never)"),
        ));
    }
    Ok(c)
}

fn not_set_up() -> ApiError {
    ApiError::new(
        ErrorCode::Conflict,
        "captions aren't set up: an admin chooses where they go in Config ▸ Captions",
    )
}

/// The picture's captions: the lines, oldest on top, white on a dark band at the bottom of
/// the frame (nothing when there are none).
pub(super) fn band(lines: &[String]) -> title::Title {
    const ROW: f32 = 0.06;
    const BOTTOM: f32 = 0.93;
    let mut layers = Vec::new();
    if !lines.is_empty() {
        let n = lines.len() as f32;
        let top = BOTTOM - ROW * n;
        layers.push(title::Layer {
            rect: (0.08, top - 0.012, 0.84, ROW * n + 0.024),
            kind: title::LayerKind::Box {
                colour: title::Rgba(0, 0, 0, 200),
                radius: 0.05,
            },
            visible: true,
        });
        for (i, line) in lines.iter().enumerate() {
            layers.push(title::Layer {
                rect: (0.1, top + ROW * i as f32, 0.8, ROW),
                kind: title::LayerKind::Text(title::Text {
                    // `{` starts a field's placeholder in the engine's text.
                    text: line.replace('{', "{{"),
                    size: 0.042,
                    colour: title::Rgba::WHITE,
                    align: title::HAlign::Centre,
                    valign: title::VAlign::Middle,
                    wrap: false,
                    ..title::Text::default()
                }),
                visible: true,
            });
        }
    }
    title::Title {
        layers,
        ..title::Title::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_setup_is_checked() {
        let ok = TranseptCaptions {
            mode: TranseptCaptionsMode::Both,
            lines: 3,
            clear_after_s: 0,
            ..TranseptCaptions::default()
        };
        assert!(checked(ok.clone()).is_ok());
        let e = checked(TranseptCaptions {
            lines: 0,
            ..ok.clone()
        })
        .unwrap_err();
        assert_eq!(e.field.as_deref(), Some("lines"));
        let e = checked(TranseptCaptions {
            lines: 4,
            ..ok.clone()
        })
        .unwrap_err();
        assert_eq!(e.field.as_deref(), Some("lines"));
        let e = checked(TranseptCaptions {
            clear_after_s: 61,
            ..ok
        })
        .unwrap_err();
        assert_eq!(e.field.as_deref(), Some("clearAfterS"));
    }

    #[test]
    fn the_band_has_a_row_per_line_and_nothing_when_cleared() {
        assert!(band(&[]).layers.is_empty());
        let t = band(&["Please stand".into(), "and {sing}".into()]);
        // The box, then one text per line, oldest on top.
        assert_eq!(t.layers.len(), 3);
        let rows: Vec<(f32, String)> = t.layers[1..]
            .iter()
            .map(|l| match &l.kind {
                title::LayerKind::Text(x) => (l.rect.1, x.text.clone()),
                _ => panic!("a text"),
            })
            .collect();
        assert!(rows[0].0 < rows[1].0);
        assert_eq!(rows[0].1, "Please stand");
        assert_eq!(rows[1].1, "and {{sing}");
    }

    #[test]
    fn modes_say_where_captions_go() {
        use TranseptCaptionsMode as M;
        assert!(!M::Off.closed() && !M::Off.picture());
        assert!(M::Closed.closed() && !M::Closed.picture());
        assert!(!M::Picture.closed() && M::Picture.picture());
        assert!(M::Both.closed() && M::Both.picture());
    }
}
