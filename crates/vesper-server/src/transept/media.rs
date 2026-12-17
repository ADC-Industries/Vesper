//! **Transept's previews as IDN media** (capability `transeptIdnMedia`; `docs/TRANSEPT-PLAN.md`,
//! "Previews as IDN media"): the Transept app on a PC of the site receives Program, Preview and
//! the multiview as IDN sources through the PC's IDN Node (the site's encryption; on the
//! server's own machine IDN's shared-memory rings, with no encode at all) instead of H.264 or
//! JPEG over the video socket. The sources are the switcher engine's own outputs, named as IDN
//! names them:
//!
//! - `program`: the program, `HOST (Transept)` (announced while there is a scene to put on it);
//! - `preview`: the preview bus, `HOST (Transept (Preview))` (the engine's `preview_output`,
//!   on from its start: the preview bus is drawn for the transitions anyway);
//! - `inputs`: the multiview, `HOST (Transept (Multiview))` (1920 × 1080, about 15 pictures a
//!   second), sent only **while a client holds it** ([`MediaHold`]): the first hold turns the
//!   engine's `multiview_output` on, the last one let go turns it off, and an engine started
//!   while one is held sends it from its start (`SwitcherConfig::multiview_output`).
//!
//! IDN encodes an output's pictures only for the receivers it has, at the size each asks for
//! (`InputConfig::max_size`; receivers asking the same size share one encode), so a source
//! nobody receives costs its drawing only, and the app's low-resolution request is the
//! preview profile. The video socket carries the request (`subscribe` with `format: "idn"`)
//! and the answer (`idnSource`); a hold lasts while the stream stays subscribed so on that
//! socket (`api/transept_video.rs`).

use super::*;
use protocol::TranseptVideoStream;

/// The holders of the multiview's IDN source.
#[derive(Default)]
pub(super) struct Media {
    pub(super) multiview: Mutex<usize>,
}

/// Where a stream's IDN media comes from (the engine's output).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MediaSource {
    /// The source's full name on the network, `HOST (name)`.
    pub source: String,
    /// Its port on this machine.
    pub port: Option<u16>,
}

/// A stream's IDN source held for one subscriber: the multiview stays sent while one is held.
/// Let go when dropped (the multiview's stop, which blocks, is then run off the async runtime).
pub struct MediaHold {
    transept: Weak<Transept>,
    multiview: bool,
    stream: TranseptVideoStream,
    /// The engine it was taken from ([`Engine::generation`]).
    generation: u64,
}

impl std::fmt::Debug for MediaHold {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MediaHold")
            .field("multiview", &self.multiview)
            .finish()
    }
}

impl Drop for MediaHold {
    fn drop(&mut self) {
        if !self.multiview {
            return;
        }
        let Some(t) = self.transept.upgrade() else {
            return;
        };
        // Stopping the engine's output blocks: never on an async worker.
        match tokio::runtime::Handle::try_current() {
            Ok(rt) => {
                rt.spawn_blocking(move || t.release_multiview());
            }
            Err(_) => t.release_multiview(),
        }
    }
}

/// The engine's output kind (`Switcher::outputs`) a stream comes from as IDN media: `None` for
/// the streams that aren't offered so (the vertical version's).
pub fn output_kind(stream: TranseptVideoStream) -> Option<&'static str> {
    match stream {
        TranseptVideoStream::Program => Some("program"),
        TranseptVideoStream::Preview => Some("preview"),
        TranseptVideoStream::Inputs => Some("multiview"),
        TranseptVideoStream::VertProgram | TranseptVideoStream::VertPreview => None,
    }
}

impl Transept {
    /// The IDN source of `stream` and a hold on it (the multiview is sent while one is held);
    /// `Err` with why not, for people: the stream isn't offered as IDN media, Transept isn't
    /// running, or the engine has no such output. Blocking (the engine starts and stops an
    /// output): call it off the async runtime.
    pub fn media_source(
        self: &Arc<Self>,
        stream: TranseptVideoStream,
    ) -> Result<(MediaSource, MediaHold), String> {
        let kind = output_kind(stream).ok_or_else(|| {
            format!(
                "{} isn't offered as IDN media: subscribe as h264 or jpeg",
                stream.name()
            )
        })?;
        let (engine, published) = {
            let inner = lock(&self.inner);
            (inner.engine.clone(), inner.program_published)
        };
        let engine = engine.ok_or_else(|| self.not_running_reason())?;
        // The program isn't announced (so no receiver finds it by name) while there is no
        // scene to put on it.
        if stream == TranseptVideoStream::Program && !published {
            return Err("nothing is on program yet".into());
        }
        let multiview = stream == TranseptVideoStream::Inputs;
        if multiview {
            let mut n = lock(&self.media.multiview);
            if *n == 0
                && let Err(e) = engine.sw.multiview_output(true)
            {
                return Err(format!("the multiview isn't sent as IDN media: {e}"));
            }
            *n += 1;
        }
        // From here the hold lets the multiview go again if the output isn't found.
        let hold = MediaHold {
            transept: Arc::downgrade(self),
            multiview,
            stream,
            generation: engine.generation,
        };
        let found = engine
            .sw
            .outputs()
            .into_iter()
            .find(|(k, _, _)| *k == kind)
            .map(|(_, source, port)| MediaSource {
                source,
                port: (port != 0).then_some(port),
            });
        match found {
            Some(s) => Ok((s, hold)),
            None => Err(format!("the switcher engine sends no {kind} output")),
        }
    }

    /// Why `hold`'s IDN source is gone, for people (`None`: it is still sent): the engine
    /// stopped or started again (the subscriber asks again for the new engine's source), or
    /// the program was taken out of the source lists. Doesn't block.
    pub fn media_gone(&self, hold: &MediaHold) -> Option<String> {
        let gone = {
            let inner = lock(&self.inner);
            match &inner.engine {
                None => None,
                Some(e) if e.generation != hold.generation => {
                    Some("the switcher engine started again".to_string())
                }
                Some(_)
                    if hold.stream == TranseptVideoStream::Program && !inner.program_published =>
                {
                    Some("nothing is on program yet".to_string())
                }
                Some(_) => return None,
            }
        };
        Some(gone.unwrap_or_else(|| self.not_running_reason()))
    }

    /// After an engine started: it sends the multiview only while a hold is kept, so a hold
    /// let go while it was starting (the count read before it ran) switches it off again.
    pub(super) fn multiview_check(&self, engine: &Engine) {
        let n = lock(&self.media.multiview);
        if *n == 0
            && let Err(e) = engine.sw.multiview_output(false)
        {
            tracing::warn!("Transept: the multiview's IDN source didn't stop: {e}");
        }
    }

    /// Why there is no engine to take IDN media from.
    fn not_running_reason(&self) -> String {
        if self.stopping.load(Ordering::Relaxed) {
            return "the server is stopping".into();
        }
        let inner = lock(&self.inner);
        match &inner.problem {
            Some(p) => format!("the engine stopped: {p}"),
            None if inner.doc.enabled => "the engine is starting".into(),
            None => "Transept is off".into(),
        }
    }

    /// A multiview hold let go: the last one stops the engine sending it.
    fn release_multiview(&self) {
        let mut n = lock(&self.media.multiview);
        *n = n.saturating_sub(1);
        if *n == 0
            && let Some(engine) = lock(&self.inner).engine.clone()
            && let Err(e) = engine.sw.multiview_output(false)
        {
            tracing::warn!("Transept: the multiview's IDN source didn't stop: {e}");
        }
    }

    /// How many hold the multiview's IDN source now (tests, the status).
    pub fn multiview_holders(&self) -> usize {
        *lock(&self.media.multiview)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn program_preview_and_the_multiview_are_offered_the_vertical_streams_not() {
        assert_eq!(output_kind(TranseptVideoStream::Program), Some("program"));
        assert_eq!(output_kind(TranseptVideoStream::Preview), Some("preview"));
        assert_eq!(output_kind(TranseptVideoStream::Inputs), Some("multiview"));
        assert_eq!(output_kind(TranseptVideoStream::VertProgram), None);
        assert_eq!(output_kind(TranseptVideoStream::VertPreview), None);
    }

    #[test]
    fn without_an_engine_the_reason_is_told_and_nothing_is_held() {
        let dir = std::env::temp_dir().join(format!("transept-media-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(dir.join(SETTINGS_FILE).parent().unwrap()).unwrap();
        let (tx, _) = broadcast::channel(4);
        let t = Arc::new(Transept::load(&dir, tx));
        let e = t.media_source(TranseptVideoStream::Inputs).unwrap_err();
        assert_eq!(e, "Transept is off");
        assert_eq!(t.multiview_holders(), 0);
        let e = t
            .media_source(TranseptVideoStream::VertProgram)
            .unwrap_err();
        assert!(e.contains("isn't offered as IDN media"), "{e}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
