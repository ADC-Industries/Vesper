//! Vesper Transept's preview video: Program, Preview and the inputs strip as H.264 over a
//! WebSocket of its own, `/api/v1/transept/video` (see the README, "Transept", and
//! `docs/TRANSEPT-PLAN.md`, "Preview video in the app").
//!
//! The client sends JSON text messages ([`TranseptVideoRequest`]), the server answers with
//! text messages ([`TranseptVideoMessage`]) and binary ones: a [`TranseptVideoHeader`]
//! ([`TRANSEPT_VIDEO_HEADER_LEN`] bytes, little-endian), then one H.264 access unit in Annex B
//! (start codes; SPS and PPS before every IDR), or one JPEG in the fallback format.
//!
//! ```text
//! offset  size  field
//!      0     1  header version (1)
//!      1     1  stream: 0 program, 1 preview, 2 inputs
//!      2     1  flags: bit 0 keyframe (IDR; every JPEG), bit 1 discontinuity (frames were
//!               dropped before this one)
//!      3     1  reserved (0)
//!      4     4  generation, u32
//!      8     8  frame sequence, u64 (grows by 1 per encoded frame of the stream)
//!     16     8  the engine's frame time in µs, u64
//!     24     …  access unit (Annex B) or JPEG
//! ```

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// Size of the header in front of each access unit.
pub const TRANSEPT_VIDEO_HEADER_LEN: usize = 24;

/// The header version this server writes.
pub const TRANSEPT_VIDEO_HEADER_VERSION: u8 = 1;

/// Header flag: the access unit is an IDR with SPS and PPS in front (every JPEG has it).
pub const TRANSEPT_VIDEO_KEYFRAME: u8 = 1;

/// Header flag: frames of this stream were dropped for this client before this one.
pub const TRANSEPT_VIDEO_DISCONTINUITY: u8 = 2;

/// The most JPEG pictures a second the fallback format sends.
pub const TRANSEPT_VIDEO_JPEG_FPS: u32 = 15;

/// One of the video streams.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum TranseptVideoStream {
    /// The program bus.
    Program,
    /// The preview bus.
    Preview,
    /// The engine's multiview, which the client crops into input tiles.
    Inputs,
    /// The vertical version's program (while it is made).
    VertProgram,
    /// The vertical version's preview: the vertical framing of the scene on its preview.
    VertPreview,
}

impl TranseptVideoStream {
    /// Every stream, in wire order.
    pub const ALL: [TranseptVideoStream; 5] = [
        TranseptVideoStream::Program,
        TranseptVideoStream::Preview,
        TranseptVideoStream::Inputs,
        TranseptVideoStream::VertProgram,
        TranseptVideoStream::VertPreview,
    ];

    /// Its number in the header.
    pub fn wire(self) -> u8 {
        self as u8
    }

    /// The stream of a header's number.
    pub fn from_wire(b: u8) -> Option<Self> {
        Self::ALL.get(b as usize).copied()
    }

    /// Its name in the JSON messages.
    pub fn name(self) -> &'static str {
        match self {
            TranseptVideoStream::Program => "program",
            TranseptVideoStream::Preview => "preview",
            TranseptVideoStream::Inputs => "inputs",
            TranseptVideoStream::VertProgram => "vertProgram",
            TranseptVideoStream::VertPreview => "vertPreview",
        }
    }
}

/// How a stream is sent.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum TranseptVideoFormat {
    /// H.264 access units (WebCodecs).
    #[default]
    H264,
    /// JPEG pictures at most [`TRANSEPT_VIDEO_JPEG_FPS`] a second, for a client without an
    /// H.264 decoder.
    Jpeg,
    /// IDN media (capability `transeptIdnMedia`): no pictures on this socket; the stream is
    /// answered with [`TranseptVideoMessage::IdnSource`], the IDN source to receive it from
    /// (through the PC's IDN Node), kept offered while the stream stays subscribed so. Only
    /// `program`, `preview` and `inputs`; the vertical streams answer `streamError`.
    Idn,
}

/// Why a stream has no pictures, for the app ([`TranseptVideoMessage::StreamError`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum TranseptVideoErrorCode {
    /// No H.264 encoder opened on this machine (or it failed): subscribe in the JPEG format.
    NoEncoder,
}

/// A message from the client (JSON text).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum TranseptVideoRequest {
    /// Starts these streams (others stay as they are) in `format` (absent: `h264`); a stream
    /// subscribed again changes to that format. Each is answered with a `stream` message
    /// before its first picture.
    Subscribe {
        /// The streams.
        streams: Vec<TranseptVideoStream>,
        /// How they are sent.
        #[serde(default)]
        #[ts(optional)]
        format: Option<TranseptVideoFormat>,
    },
    /// Stops these streams.
    Unsubscribe {
        /// The streams.
        streams: Vec<TranseptVideoStream>,
    },
}

/// A text message from the server (JSON).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum TranseptVideoMessage {
    /// What a stream's pictures are from here on, sent before its first picture after each
    /// subscribe and each new generation: a new `generation` (size, rate or layout changed, an
    /// engine restart) or `codec` (the format asked changed) means configuring the decoder
    /// again.
    Stream {
        /// The stream.
        stream: TranseptVideoStream,
        /// The generation its pictures' headers carry.
        generation: u32,
        /// For WebCodecs: `avc1.` and the SPS's profile, constraint flags and level in hex
        /// (e.g. `avc1.4D401F`); `jpeg` in the fallback format.
        codec: String,
        /// Picture width in pixels.
        width: u32,
        /// Picture height in pixels.
        height: u32,
        /// Pictures a second (the engine's rate; at most [`TRANSEPT_VIDEO_JPEG_FPS`] for JPEG).
        fps: f64,
    },
    /// A stream has no pictures for now: no picture source (Transept isn't running), its
    /// pictures stopped after it had some (Transept turned off, the engine restarting or
    /// stopped, nothing on preview), or no H.264 encoder opened on this machine (the JPEG
    /// format still works). Pictures follow with a `stream` message and a keyframe when they
    /// come.
    StreamError {
        /// The stream.
        stream: TranseptVideoStream,
        /// Why, for people.
        message: String,
        /// Why, for the app (absent: no picture source, or its pictures stopped).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        code: Option<TranseptVideoErrorCode>,
    },
    /// The IDN source a stream subscribed as [`TranseptVideoFormat::Idn`] comes from: the
    /// switcher engine's output, received through the PC's IDN Node (site encryption) or,
    /// on the server's own machine, from its shared memory. Sent again when it changes (an
    /// engine restart). A `streamError` instead says why there is none (the client then
    /// subscribes in `h264` or `jpeg`).
    IdnSource {
        /// The stream.
        stream: TranseptVideoStream,
        /// The source's full name on the network, `HOST (name)`.
        source: String,
        /// Its port on the server's machine (for a client that reaches the server directly:
        /// `<server address>:<port>`); absent when not known.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        port: Option<u16>,
    },
    /// A message from the client couldn't be read.
    Error {
        /// Why, for people.
        message: String,
    },
}

/// The header of a binary video message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TranseptVideoHeader {
    /// The stream.
    pub stream: TranseptVideoStream,
    /// [`TRANSEPT_VIDEO_KEYFRAME`] and [`TRANSEPT_VIDEO_DISCONTINUITY`].
    pub flags: u8,
    /// The stream's generation (its last `stream` message's).
    pub generation: u32,
    /// The frame's number in the stream: one more per encoded frame.
    pub sequence: u64,
    /// The engine's frame time, µs.
    pub time_us: u64,
}

impl TranseptVideoHeader {
    /// A keyframe.
    pub fn keyframe(&self) -> bool {
        self.flags & TRANSEPT_VIDEO_KEYFRAME != 0
    }

    /// Frames were dropped before this one.
    pub fn discontinuity(&self) -> bool {
        self.flags & TRANSEPT_VIDEO_DISCONTINUITY != 0
    }

    /// The header bytes.
    pub fn to_bytes(&self) -> [u8; TRANSEPT_VIDEO_HEADER_LEN] {
        let mut b = [0u8; TRANSEPT_VIDEO_HEADER_LEN];
        b[0] = TRANSEPT_VIDEO_HEADER_VERSION;
        b[1] = self.stream.wire();
        b[2] = self.flags;
        b[4..8].copy_from_slice(&self.generation.to_le_bytes());
        b[8..16].copy_from_slice(&self.sequence.to_le_bytes());
        b[16..24].copy_from_slice(&self.time_us.to_le_bytes());
        b
    }

    /// A whole binary message: header + payload.
    pub fn encode(&self, payload: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(TRANSEPT_VIDEO_HEADER_LEN + payload.len());
        out.extend_from_slice(&self.to_bytes());
        out.extend_from_slice(payload);
        out
    }

    /// Splits a binary message into its header and payload (`None`: too short, another
    /// header version, or an unknown stream).
    pub fn decode(message: &[u8]) -> Option<(TranseptVideoHeader, &[u8])> {
        if message.len() < TRANSEPT_VIDEO_HEADER_LEN || message[0] != TRANSEPT_VIDEO_HEADER_VERSION
        {
            return None;
        }
        let header = TranseptVideoHeader {
            stream: TranseptVideoStream::from_wire(message[1])?,
            flags: message[2],
            generation: u32::from_le_bytes(message[4..8].try_into().ok()?),
            sequence: u64::from_le_bytes(message[8..16].try_into().ok()?),
            time_us: u64::from_le_bytes(message[16..24].try_into().ok()?),
        };
        Some((header, &message[TRANSEPT_VIDEO_HEADER_LEN..]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idn_format_and_source_message_on_the_wire() {
        let r: TranseptVideoRequest = serde_json::from_str(
            r#"{"type":"subscribe","streams":["program","inputs"],"format":"idn"}"#,
        )
        .unwrap();
        assert_eq!(
            r,
            TranseptVideoRequest::Subscribe {
                streams: vec![TranseptVideoStream::Program, TranseptVideoStream::Inputs],
                format: Some(TranseptVideoFormat::Idn),
            }
        );
        let m = TranseptVideoMessage::IdnSource {
            stream: TranseptVideoStream::Preview,
            source: "BOX (Transept (Preview))".into(),
            port: Some(5962),
        };
        let v = serde_json::to_value(&m).unwrap();
        assert_eq!(
            v,
            serde_json::json!({"type": "idnSource", "stream": "preview",
                "source": "BOX (Transept (Preview))", "port": 5962})
        );
        let m = TranseptVideoMessage::IdnSource {
            stream: TranseptVideoStream::Program,
            source: "BOX (Transept)".into(),
            port: None,
        };
        assert!(serde_json::to_value(&m).unwrap().get("port").is_none());
    }

    #[test]
    fn header_round_trips() {
        let h = TranseptVideoHeader {
            stream: TranseptVideoStream::Inputs,
            flags: TRANSEPT_VIDEO_KEYFRAME | TRANSEPT_VIDEO_DISCONTINUITY,
            generation: 0x0102_0304,
            sequence: 0x1112_1314_1516_1718,
            time_us: 0x2122_2324_2526_2728,
        };
        let m = h.encode(&[0, 0, 0, 1, 0x65]);
        assert_eq!(m.len(), TRANSEPT_VIDEO_HEADER_LEN + 5);
        assert_eq!(&m[..4], &[1, 2, 3, 0]);
        assert_eq!(&m[4..8], &[4, 3, 2, 1]);
        let (back, payload) = TranseptVideoHeader::decode(&m).unwrap();
        assert_eq!(back, h);
        assert!(back.keyframe() && back.discontinuity());
        assert_eq!(payload, &[0, 0, 0, 1, 0x65]);
        assert!(TranseptVideoHeader::decode(&m[..23]).is_none());
        let mut v2 = m.clone();
        v2[0] = 2;
        assert!(TranseptVideoHeader::decode(&v2).is_none());
    }

    #[test]
    fn messages_read_as_documented() {
        let r: TranseptVideoRequest =
            serde_json::from_str(r#"{"type":"subscribe","streams":["program","inputs"]}"#).unwrap();
        assert_eq!(
            r,
            TranseptVideoRequest::Subscribe {
                streams: vec![TranseptVideoStream::Program, TranseptVideoStream::Inputs],
                format: None
            }
        );
        let m = TranseptVideoMessage::Stream {
            stream: TranseptVideoStream::Program,
            generation: 1,
            codec: "avc1.4D401F".into(),
            width: 1280,
            height: 720,
            fps: 30.0,
        };
        assert_eq!(
            serde_json::to_value(&m).unwrap(),
            serde_json::json!({"type": "stream", "stream": "program", "generation": 1,
                "codec": "avc1.4D401F", "width": 1280, "height": 720, "fps": 30.0})
        );
    }
}
