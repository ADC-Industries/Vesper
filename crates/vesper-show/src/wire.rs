//! What the control side and the display say to each other.
//!
//! Control owns the show: its state, the documents, the rules. The display (`vesper-display`)
//! holds what plays and what is seen: players, the mixer, the renderer, the outputs. They share
//! nothing; everything goes over one connection each way, in order, and all of it can be
//! written down as JSON (`docs/DISPLAY-PROGRAM-DESIGN.md`):
//!
//! - control → display ([`ToDisplay`]): whole show states with the documents they name (never
//!   "do this now": a state says what should be on, the display makes it so), transport
//!   commands by play ID, and questions.
//! - display → control ([`FromDisplay`]): when a state is done, how the plays, screens and
//!   sound are doing, what can't be shown, and answers.
//!
//! A new variant or field is all it takes to say more; both sides are the same build.

use crate::bundle::{Bundle, Doc};
use crate::playout::Transport;
use crate::signage::Programme;
use model::{AudioInputId, Layer};
use protocol::{
    ApiError, AudioInputDeviceState, AudioInputLevels, AudioOutputState, CaptionsState,
    FontIssueInfo, LiveSource, NoticeLevel, PlaybackState, ScreenState,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Instant;

/// Control → display, in order.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum ToDisplay {
    /// A document the next state names.
    Doc(Doc),
    /// What is live from now on.
    Show(Box<Show>),
    /// The signage channels, and what their feeds and the weather say.
    Signage(Box<Programme>),
    /// The media library's font files on this machine.
    Fonts(Vec<PathBuf>),
    /// The discovery server to find network sources with (`None`: mDNS).
    Discovery(Option<String>),
    /// Whether to say when the renderer is done with each pass ([`FromDisplay::Pass`]).
    Passes(bool),
    /// A transport command.
    Transport {
        /// For the answer.
        id: u64,
        /// The play.
        play: u64,
        /// What to do with it.
        op: TransportOp,
    },
    /// A question or a request.
    Ask {
        /// For the answer.
        id: u64,
        /// What.
        ask: Ask,
    },
}

/// A state to show.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Show {
    /// Counts the states; [`FromDisplay::Done`] names it.
    pub seq: u64,
    /// The state and what it needs.
    pub bundle: Bundle,
}

/// A transport command.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum TransportOp {
    /// Goes on (from the start when it had ended).
    Play,
    /// Stands still.
    Pause,
    /// One or the other.
    Toggle,
    /// To this place in the pass, seconds.
    Seek(f64),
    /// By so many seconds.
    Skip(f64),
    /// Plays from the start.
    Restart,
}

/// What control asks. The answer is JSON of the type named.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Ask {
    /// Plays a test tone (Hz, seconds). `()`
    Tone(f64, f64),
    /// Takes the caption lines off the screens. `()`
    ClearCaptions,
    /// The captions settings. [`model::CaptionsConfig`]
    CaptionsConfig,
    /// New captions settings. [`model::CaptionsConfig`]
    SaveCaptions(Box<model::CaptionsConfig>),
    /// A caption line from elsewhere. `()`
    CaptionLine {
        /// The text.
        text: String,
        /// It won't be corrected any more.
        is_final: bool,
    },
    /// The speech models. `Vec<`[`protocol::CaptionModel`]`>`
    CaptionModels,
    /// The GPUs captions can use. `Vec<`[`protocol::CaptionGpu`]`>`
    CaptionGpus,
    /// The playback devices. `Vec<`[`protocol::AudioDeviceInfo`]`>`
    AudioDevices,
    /// The network sources. `Vec<`[`LiveSource`]`>`
    Sources,
    /// A source's newest picture, a JPEG so wide at most. `Option<`[`Jpeg`]`>`
    SourcePicture {
        /// Its name.
        source: String,
        /// Pixels.
        width: u32,
    },
    /// A screen's picture for a preview, unless it is still the one `seen`.
    /// `Option<`[`Preview`]`>`
    Preview {
        /// The screen.
        screen: model::ScreenId,
        /// Pixels.
        width: u32,
        /// [`Preview::stamp`] of the last one.
        seen: Option<u64>,
    },
    /// The numbers of `GET /server/stats`. [`Numbers`]
    Numbers,
    /// A display shows its name for a moment. `()`
    IdentifyDisplay(String),
    /// Recording and streaming. (Each its own.)
    Capture(Capture),
}

/// What control asks of the recording and the streams (`vesper-display`'s `gateways`).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Capture {
    /// [`protocol::StreamingSettings`]
    Settings,
    /// [`protocol::StreamingStatus`]
    Status,
    /// [`protocol::StreamingSettings`]
    SetRecording(protocol::RecordingSettings),
    /// [`protocol::StreamTarget`]
    AddTarget(protocol::StreamTarget),
    /// [`protocol::StreamTarget`]
    UpdateTarget(String, protocol::StreamTarget),
    /// `()`
    DeleteTarget(String),
    /// [`protocol::StreamingStatus`]
    StartStream(String, Option<model::ScreenId>),
    /// [`protocol::StreamingStatus`]
    StopStream(String),
    /// [`protocol::StreamingStatus`]
    StartRecording(Option<model::ScreenId>),
    /// [`protocol::StreamingStatus`]
    StopRecording,
    /// [`protocol::StreamingStatus`]
    SplitRecording,
    /// A capture action of the show. `()`
    Run(model::CaptureOperation),
}

/// A picture as JPEG (base64 in JSON).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Jpeg(#[serde(with = "base64_bytes")] pub Vec<u8>);

/// A preview message ([`protocol::PreviewFrameHeader`] and the JPEG).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Preview {
    /// Tells this picture from the others of its screen and width.
    pub stamp: u64,
    /// The message.
    pub message: Jpeg,
}

mod base64_bytes {
    use base64::Engine;
    use base64::engine::general_purpose::STANDARD;
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(b: &[u8], s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&STANDARD.encode(b))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<u8>, D::Error> {
        let s = std::borrow::Cow::<str>::deserialize(d)?;
        STANDARD.decode(&*s).map_err(serde::de::Error::custom)
    }
}

/// Display → control, in order.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum FromDisplay {
    /// First on every connection: the state it has, with where each play is by now. A control
    /// that was started again goes on from it (`None`: it never had one).
    Kept(Option<Box<crate::show::ShowState>>),
    /// State `seq` is on: its screens and outputs run and the plays it brought are open, have
    /// failed, or are no longer wanted.
    Done {
        /// [`Show::seq`].
        seq: u64,
    },
    /// State `seq` can't be taken for want of a document: all of them have to come again.
    Refused {
        /// [`Show::seq`].
        seq: u64,
        /// What is missing.
        why: String,
    },
    /// A play is open.
    Opened {
        /// The play.
        play: u64,
        /// Its layer.
        layer: Layer,
        /// The layer's change ([`crate::show::LayerChange::seq`]) it belongs to: its transition
        /// starts now that there is a picture.
        change: Option<u64>,
        /// Now.
        #[serde(with = "vesper_clock::instant")]
        at: Instant,
    },
    /// A play can't be opened (a notice said why).
    Failed {
        /// The play.
        play: u64,
    },
    /// What plays.
    Plays(Vec<PlayNow>),
    /// How everything is.
    Status(Box<Status>),
    /// The meters.
    Meters(Meters),
    /// The renderer is done with a pass over the screens, or was asked ([`ToDisplay::Passes`]).
    Pass {
        /// A moving screen needs the next one then (`None`: nothing moves).
        #[serde(with = "vesper_clock::option")]
        next: Option<Instant>,
    },
    /// Something for the operators.
    Notice {
        /// How bad.
        level: NoticeLevel,
        /// The text.
        message: String,
        /// Replaces the one with the same key.
        key: Option<String>,
    },
    /// What drawing couldn't do as asked, since the last one.
    Report(Report),
    /// A finished caption line.
    Caption(String),
    /// The network sources changed.
    Sources(Vec<LiveSource>),
    /// The answer to a [`ToDisplay::Transport`] or [`ToDisplay::Ask`].
    Answer {
        /// Its ID.
        id: u64,
        /// The answer.
        result: Result<serde_json::Value, ApiError>,
    },
}

/// A play as it is.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct PlayNow {
    /// Its ID.
    pub play: u64,
    /// Its layer.
    pub layer: Layer,
    /// Where it is, and how it moves on.
    pub line: Transport,
    /// Timeline time of its end (`None`: loops forever, or not known).
    pub end: Option<f64>,
    /// Playing, paused, at its end.
    pub state: PlaybackState,
    /// Decoded by the GPU.
    pub hw: bool,
}

impl PlayNow {
    /// The place within the pass at `at`, as the player itself says it.
    pub fn position_at(&self, at: Instant) -> f64 {
        let t = self.line.time_at(at);
        let t = self.end.map_or(t, |e| t.min(e));
        match self.line.length.filter(|l| *l > 0.0) {
            Some(len) => {
                let off = t - (t / len).floor() * len;
                // The very end of the last pass shows as the end, not as 0.
                if off < 1e-6 && t > 0.0 && self.end.is_some_and(|e| t >= e - 1e-6) {
                    len
                } else {
                    off
                }
            }
            None => t,
        }
    }
}

/// How the display is.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Status {
    /// The GPU.
    pub adapter: Option<render::AdapterSummary>,
    /// The running screens in order (what only control knows is left at its default).
    pub screens: Vec<ScreenState>,
    /// The monitors and projectors.
    pub displays: Vec<::displays::Display>,
    /// Where they come from.
    pub display_backend: String,
    /// Why there are none.
    pub display_problem: Option<String>,
    /// The sound card.
    pub sound: SoundNow,
    /// The audio inputs' devices.
    pub inputs: BTreeMap<AudioInputId, (AudioInputDeviceState, Option<String>)>,
    /// The captions.
    pub captions: CaptionsState,
    /// It records.
    pub recording: bool,
    /// It streams.
    pub streaming: bool,
}

/// The sound card.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SoundNow {
    /// The device asked for.
    pub device: String,
    /// How it is.
    pub state: AudioOutputState,
    /// Why.
    pub detail: Option<String>,
    /// The master bus.
    pub levels: Vec<f64>,
    /// Gaps so far.
    pub xruns: u64,
}

/// The meters.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Meters {
    /// The master bus.
    pub levels: Vec<f64>,
    /// Gaps so far.
    pub xruns: u64,
    /// The audio inputs.
    pub inputs: Vec<AudioInputLevels>,
}

/// `GET /server/stats`, the display's part.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Numbers {
    /// The screens' pacing.
    pub screens: Vec<protocol::ScreenPacing>,
    /// The videos.
    pub videos: Vec<protocol::VideoStats>,
    /// The renderer's caches.
    pub caches: Vec<protocol::CacheSize>,
    /// The sound card's gaps.
    pub xruns: u64,
}

/// What drawing couldn't do as asked (the server's diagnostics).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Report {
    /// Fonts that weren't matched exactly, with the PostScript name asked for.
    pub fonts: Vec<(Option<String>, FontIssueInfo)>,
    /// Media: source, problem, uses.
    pub media: Vec<(String, String, u64)>,
    /// What isn't supported, with uses.
    pub unsupported: Vec<(String, u64)>,
    /// Anything else, with how often.
    pub notes: Vec<(String, u64)>,
}

impl Report {
    /// Takes what `renderer` noted; `notes`: kind (`media`: a file that couldn't be located)
    /// and text.
    pub fn of(renderer: &mut render::Renderer, notes: Vec<(&str, String)>) -> Report {
        let r = renderer.take_report();
        let mut out = Report {
            fonts: (r.fonts.iter())
                .map(|f| (f.requested.postscript_name.clone(), font_issue(f)))
                .collect(),
            media: (r.media.iter())
                .map(|m| (m.source.clone(), m.problem.clone(), m.uses))
                .collect(),
            unsupported: r.unsupported.iter().map(|(u, n)| (u.clone(), *n)).collect(),
            notes: Vec::new(),
        };
        for (kind, text) in notes {
            if kind == "media" {
                out.media.push((text, "not located".into(), 1));
            } else {
                out.notes.push((text, 1));
            }
        }
        out
    }

    /// Nothing in it.
    pub fn is_empty(&self) -> bool {
        self.fonts.is_empty()
            && self.media.is_empty()
            && self.unsupported.is_empty()
            && self.notes.is_empty()
    }

    /// Adds a later one.
    pub fn add(&mut self, o: Report) {
        for f in o.fonts {
            let same = |x: &FontIssueInfo| {
                FontIssueInfo {
                    uses: f.1.uses,
                    ..x.clone()
                } == f.1
            };
            match (self.fonts.iter_mut()).find(|x| x.0 == f.0 && same(&x.1)) {
                Some(x) => x.1.uses += f.1.uses,
                None => self.fonts.push(f),
            }
        }
        for (s, p, n) in o.media {
            match self.media.iter_mut().find(|m| m.0 == s && m.1 == p) {
                Some(m) => m.2 += n,
                None => self.media.push((s, p, n)),
            }
        }
        for (mine, new) in [
            (&mut self.unsupported, o.unsupported),
            (&mut self.notes, o.notes),
        ] {
            for (t, n) in new {
                match mine.iter_mut().find(|m| m.0 == t) {
                    Some(m) => m.1 += n,
                    None => mine.push((t, n)),
                }
            }
        }
    }
}

fn font_issue(f: &render::FontIssue) -> FontIssueInfo {
    let matched = format!("{:?}", f.matched);
    FontIssueInfo {
        family: f.requested.family.clone(),
        weight: f.requested.weight as u32,
        italic: f.requested.italic,
        used_family: f.used_family.clone(),
        matched: matched[..1].to_lowercase() + &matched[1..],
        synthetic_bold: f.synthetic_bold,
        synthetic_italic: f.synthetic_italic,
        uses: f.uses,
    }
}
