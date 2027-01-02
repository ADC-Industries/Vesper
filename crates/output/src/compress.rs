//! Compressed video of this process's IDN sources: which codecs a source offers, by the
//! "Video format" chosen for its output, and which receivers had to get another one.
//!
//! Every receiver says what it can decode, and the library picks for each of them:
//!
//! | Chosen | A receiver gets |
//! |---|---|
//! | Automatic | SpeedHQ; H.264, HEVC or AV1 if it asks for compressed video or can't take SpeedHQ |
//! | SpeedHQ | SpeedHQ, also if it would like compressed video |
//! | H.264, HEVC | that, if it decodes it; else SpeedHQ |
//!
//! A receiver that takes compressed video only (an Android display) and not the chosen format
//! gets one it can show instead of a black screen ([`Chosen::cpu_codecs`]), and [`Instead`]
//! says so.

use std::io;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use idn_open_protocol::codec::{
    Codec, CodecOutput, CodecPolicy, Encoded, EncoderConfig, EncoderFactory, VideoEncoder,
};
use idn_open_protocol::shq::{Fourcc, Plane};
use model::VideoFormat;

/// Bit rate of compressed video for 1080p, in Mbit/s: these are sources on a LAN, and words
/// on a moving background show a low rate first.
const MBPS_1080P: f64 = 16.0;

/// The machine's encoders: of one codec (the GPU's, else the CPU's), or all it has (`None`).
pub type Encoders = fn(Option<Codec>) -> Arc<dyn EncoderFactory>;

static ENCODERS: Mutex<Option<Encoders>> = Mutex::new(None);

/// From now on sources started in this process offer compressed video, encoded by what
/// `encoders` gives. (A source that runs already keeps what it has.)
pub fn use_encoders(encoders: Encoders) {
    *ENCODERS.lock().unwrap_or_else(|e| e.into_inner()) = Some(encoders);
}

/// What a source whose output has `format` offers (`None`: this process has no encoders, all
/// get SpeedHQ).
pub(crate) fn offer(format: VideoFormat) -> Option<Offer> {
    let encoders = (*ENCODERS.lock().unwrap_or_else(|e| e.into_inner()))?;
    Some(offered(format, encoders))
}

/// The compressed video one source offers.
pub(crate) struct Offer {
    encoder: Arc<dyn EncoderFactory>,
    policy: CodecPolicy,
    /// A format chosen for the output is not the site's to change.
    fixed: bool,
    pub(crate) instead: Arc<Instead>,
}

impl Offer {
    /// As the library takes it.
    pub(crate) fn output(&self) -> CodecOutput {
        CodecOutput {
            policy: self.policy,
            fixed: self.fixed,
            mbps_1080p: MBPS_1080P,
            ..CodecOutput::new(self.encoder.clone())
        }
    }
}

fn offered(format: VideoFormat, encoders: Encoders) -> Offer {
    let machine = encoders(None);
    let wanted = match format {
        VideoFormat::H264 => Some(Codec::H264),
        VideoFormat::Hevc => Some(Codec::Hevc),
        VideoFormat::Automatic | VideoFormat::SpeedHq => None,
    };
    let chosen = wanted
        .map(|c| (c, encoders(Some(c))))
        .filter(|(c, f)| f.codecs().contains(c));
    let instead = Arc::new(Instead {
        format,
        missing: wanted.is_some() && chosen.is_none(),
        gets: [const { AtomicUsize::new(0) }; 3],
    });
    let encoder: Arc<dyn EncoderFactory> = match format {
        VideoFormat::Automatic => machine,
        _ => Arc::new(Chosen {
            chosen: chosen.clone(),
            machine,
            instead: instead.clone(),
        }),
    };
    Offer {
        encoder,
        policy: match chosen {
            Some(_) => CodecPolicy::Force,
            None => CodecPolicy::Offer,
        },
        fixed: format != VideoFormat::Automatic,
        instead,
    }
}

/// Which receivers of a source get another format than the chosen one.
#[derive(Debug)]
pub struct Instead {
    format: VideoFormat,
    /// This computer can't encode the chosen format.
    missing: bool,
    /// Encoders running for receivers that can't take the chosen format, by [`index`].
    gets: [AtomicUsize; 3],
}

const CODECS: [Codec; 3] = [Codec::H264, Codec::Hevc, Codec::Av1];

fn index(c: Codec) -> usize {
    match c {
        Codec::H264 => 0,
        Codec::Hevc => 1,
        Codec::Av1 => 2,
    }
}

fn name(c: Codec) -> &'static str {
    match c {
        Codec::H264 => "H.264",
        Codec::Hevc => "HEVC",
        Codec::Av1 => "AV1",
    }
}

impl Instead {
    /// What to tell the operator (`None`: nothing, as chosen).
    pub fn note(&self) -> Option<String> {
        let chosen = match self.format {
            VideoFormat::Automatic => return None,
            VideoFormat::SpeedHq => "SpeedHQ",
            VideoFormat::H264 => "H.264",
            VideoFormat::Hevc => "HEVC",
        };
        if self.missing {
            return Some(format!(
                "This computer can't encode {chosen}. Displays get a format they can play."
            ));
        }
        let gets: Vec<&str> = CODECS
            .into_iter()
            .filter(|c| self.gets[index(*c)].load(Ordering::Relaxed) > 0)
            .map(name)
            .collect();
        (!gets.is_empty()).then(|| {
            format!(
                "A display here can't play {chosen}, so it gets {}.",
                gets.join(" or ")
            )
        })
    }
}

/// The encoders of an output with a chosen format.
struct Chosen {
    /// The chosen codec and its encoder (`None`: SpeedHQ, or the machine has none).
    chosen: Option<(Codec, Arc<dyn EncoderFactory>)>,
    /// All the machine has.
    machine: Arc<dyn EncoderFactory>,
    instead: Arc<Instead>,
}

impl EncoderFactory for Chosen {
    fn codecs(&self) -> Vec<Codec> {
        self.chosen.iter().map(|(c, _)| *c).collect()
    }

    fn open(&self, cfg: &EncoderConfig) -> io::Result<Box<dyn VideoEncoder>> {
        match &self.chosen {
            Some((c, f)) if *c == cfg.codec => f.open(cfg),
            _ => Err(io::Error::other("not the chosen format")),
        }
    }

    /// The machine's other codecs, its GPU's too: the library asks for these only for a
    /// receiver that can't take SpeedHQ and decodes none of [`codecs`](Self::codecs).
    fn cpu_codecs(&self) -> Vec<Codec> {
        let mut all = self.machine.codecs();
        for c in self.machine.cpu_codecs() {
            if !all.contains(&c) {
                all.push(c);
            }
        }
        all.retain(|c| self.chosen.as_ref().is_none_or(|(x, _)| x != c));
        all
    }

    fn open_cpu(&self, cfg: &EncoderConfig) -> io::Result<Box<dyn VideoEncoder>> {
        let encoder = if self.machine.codecs().contains(&cfg.codec) {
            self.machine.open(cfg)?
        } else {
            self.machine.open_cpu(cfg)?
        };
        self.instead.gets[index(cfg.codec)].fetch_add(1, Ordering::Relaxed);
        Ok(Box::new(Counted {
            encoder,
            codec: cfg.codec,
            instead: self.instead.clone(),
        }))
    }
}

/// An encoder counted in [`Instead`] while it runs. (Our sources give their pictures in
/// memory, 8 bits and without captions: the trait's other ways in keep their defaults.)
struct Counted {
    encoder: Box<dyn VideoEncoder>,
    codec: Codec,
    instead: Arc<Instead>,
}

impl VideoEncoder for Counted {
    fn encode(
        &mut self,
        planes: &[Plane],
        layout: Fourcc,
        pts: i64,
        force_keyframe: bool,
    ) -> io::Result<Vec<Encoded>> {
        self.encoder.encode(planes, layout, pts, force_keyframe)
    }
}

impl Drop for Counted {
    fn drop(&mut self) {
        self.instead.gets[index(self.codec)].fetch_sub(1, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A machine whose GPU encodes H.264 and whose CPU encodes AV1.
    struct Machine(Option<Codec>);

    struct Nothing;

    impl VideoEncoder for Nothing {
        fn encode(&mut self, _: &[Plane], _: Fourcc, _: i64, _: bool) -> io::Result<Vec<Encoded>> {
            Ok(Vec::new())
        }
    }

    impl EncoderFactory for Machine {
        fn codecs(&self) -> Vec<Codec> {
            match self.0 {
                None | Some(Codec::H264) => vec![Codec::H264],
                Some(_) => Vec::new(),
            }
        }
        fn open(&self, _: &EncoderConfig) -> io::Result<Box<dyn VideoEncoder>> {
            Ok(Box::new(Nothing))
        }
        fn cpu_codecs(&self) -> Vec<Codec> {
            vec![Codec::Av1]
        }
        fn open_cpu(&self, _: &EncoderConfig) -> io::Result<Box<dyn VideoEncoder>> {
            Ok(Box::new(Nothing))
        }
    }

    fn machine(only: Option<Codec>) -> Arc<dyn EncoderFactory> {
        Arc::new(Machine(only))
    }

    #[test]
    fn automatic_offers_all_the_machine_has() {
        let o = offered(VideoFormat::Automatic, machine);
        assert_eq!(o.policy, CodecPolicy::Offer);
        assert!(!o.fixed);
        assert_eq!(o.encoder.codecs(), [Codec::H264]);
        assert_eq!(o.instead.note(), None);
    }

    #[test]
    fn a_chosen_format_is_the_only_one_but_for_receivers_that_cant_take_it() {
        let o = offered(VideoFormat::H264, machine);
        assert_eq!(o.policy, CodecPolicy::Force);
        assert!(o.fixed);
        assert_eq!(o.encoder.codecs(), [Codec::H264]);
        assert_eq!(o.encoder.cpu_codecs(), [Codec::Av1]);
        assert_eq!(o.instead.note(), None);
        o.instead.gets[index(Codec::Av1)].store(1, Ordering::Relaxed);
        assert_eq!(
            o.instead.note().as_deref(),
            Some("A display here can't play H.264, so it gets AV1.")
        );
    }

    #[test]
    fn speedhq_offers_no_compressed_video_but_to_receivers_that_take_nothing_else() {
        let o = offered(VideoFormat::SpeedHq, machine);
        assert_eq!(o.policy, CodecPolicy::Offer);
        assert!(o.encoder.codecs().is_empty());
        assert_eq!(o.encoder.cpu_codecs(), [Codec::H264, Codec::Av1]);
        assert_eq!(o.instead.note(), None);
    }

    #[test]
    fn a_format_this_computer_cant_encode_is_said() {
        let o = offered(VideoFormat::Hevc, machine);
        assert!(o.encoder.codecs().is_empty());
        assert_eq!(o.policy, CodecPolicy::Offer);
        assert!(o.instead.note().unwrap().contains("can't encode HEVC"));
    }
}
