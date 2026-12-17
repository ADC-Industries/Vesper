//! Actions: what happens when a slide (or macro) is triggered, besides showing the slide.
//!
//! In ProPresenter a cue holds a list of actions, one of which is "show this slide". Here showing
//! the slide is implicit and [`SlideAction`]s are the *extra* effects. The reference library
//! only uses media and prop actions; the other kinds have minimal payloads with stable links so
//! they can grow without a breaking change. Imported action types we do not model are kept
//! verbatim in [`ActionKind::Unsupported`].
//!
//! Macros ([`crate::Macro`]) hold the same actions, so every kind here works in both.

use crate::common::{ImportInfo, Link, is_default, is_true, is_zero, yes};
use crate::ids::{
    ActionId, AudioInputId, ClearGroupId, LookId, MacroId, MediaBinId, MediaBinItemId, MessageId,
    PlaylistId, PlaylistItemId, PresentationId, PropId, ScreenId, StageLayoutId, TimerId,
};
use crate::media::{MediaLayer, MediaTrigger, VideoInputTrigger};
use crate::show::ClearTarget;
use serde::{Deserialize, Serialize};

/// An action with its common envelope.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct SlideAction {
    /// Action ID (imported UUIDs are reused).
    pub id: ActionId,
    /// Disabled actions are kept but not run.
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub enabled: bool,
    /// Display name (ProPresenter uses the media file name for media actions).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub name: Option<String>,
    /// Delay after the slide is triggered, seconds.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub delay: f64,
    /// What the action does.
    pub kind: ActionKind,
    /// Import provenance.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub import: Option<ImportInfo>,
}

impl SlideAction {
    /// An enabled action with a fresh ID.
    pub fn new(kind: ActionKind) -> Self {
        SlideAction {
            id: ActionId::new(),
            enabled: true,
            name: None,
            delay: 0.0,
            kind,
            import: None,
        }
    }

    /// Put media on its layer.
    pub fn media(trigger: MediaTrigger) -> Self {
        SlideAction::new(ActionKind::Media(trigger))
    }

    /// Copy with a fresh ID.
    pub fn duplicate(&self) -> Self {
        SlideAction {
            id: ActionId::new(),
            ..self.clone()
        }
    }

    /// The media layer this action targets, if it is a media action.
    pub fn media_layer(&self) -> Option<MediaLayer> {
        match &self.kind {
            ActionKind::Media(t) => Some(t.layer),
            _ => None,
        }
    }
}

/// The action payload.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ActionKind {
    /// Put media on a layer (background image / video, foreground video, audio).
    Media(MediaTrigger),
    /// Show a live video input on the video-input layer.
    VideoInput(VideoInputTrigger),
    /// Turn a live audio input of the server's machine on or off and / or set its level. An
    /// input turned on stays on until an action turns it off, or the audio layer is cleared
    /// (`clearAll`, a clear of the audio layer or of everything). Neither `on` nor `levelDb`:
    /// nothing happens (skipped).
    AudioInput {
        /// The input.
        input: Link<AudioInputId>,
        /// `true` = on, `false` = off, absent = left as it is.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        on: Option<bool>,
        /// The input's level from now on, dB (absent = left as it is; the input document's
        /// level until an action sets one).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        level_db: Option<f64>,
    },
    /// Clear layers.
    ClearLayer {
        /// What to clear.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        targets: Vec<ClearTarget>,
    },
    /// Run a clear group.
    ClearGroup {
        /// The clear group.
        group: Link<ClearGroupId>,
    },
    /// Control a timer.
    Timer {
        /// The timer.
        timer: Link<TimerId>,
        /// Operation.
        #[serde(default, skip_serializing_if = "is_default")]
        operation: TimerOperation,
    },
    /// Show or hide a message.
    Message {
        /// The message.
        message: Link<MessageId>,
        /// `true` = show, `false` = hide.
        #[serde(default = "yes", skip_serializing_if = "is_true")]
        show: bool,
        /// Token values for this showing (unlisted tokens keep their defaults).
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        values: Vec<TokenValue>,
    },
    /// Show or hide a prop.
    Prop {
        /// The prop.
        prop: Link<PropId>,
        /// `true` = show, `false` = hide.
        #[serde(default = "yes", skip_serializing_if = "is_true")]
        show: bool,
    },
    /// Switch the live look.
    Look {
        /// The look.
        look: Link<LookId>,
    },
    /// Set the stage layout of stage screens.
    StageLayout {
        /// Assignments.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        assignments: Vec<StageAssignment>,
    },
    /// Run a macro.
    Macro {
        /// The macro.
        target: Link<MacroId>,
    },
    /// Trigger another presentation or playlist item.
    Trigger {
        /// What to trigger.
        target: TriggerTarget,
    },
    /// Where the slides triggered from now on go: audience and stage screens, or the stage
    /// screens only (the audience screens stop drawing the slide layer until a slide
    /// destination action sends slides to every screen again).
    SlideDestination {
        /// Which screens.
        #[serde(default, skip_serializing_if = "is_default")]
        target: SlideTarget,
    },
    /// Play an item of a media playlist (a media bin) on its layer, with the item's settings.
    MediaPlaylist {
        /// The media playlist (bin).
        bin: Link<MediaBinId>,
        /// The item (`None` = the bin's first item).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        item: Option<MediaBinItemId>,
    },
    /// Play an audio playlist on the audio layer, from one of its items (the playlist then
    /// continues as when its item is triggered by hand).
    AudioPlaylist {
        /// The audio playlist.
        playlist: Link<PlaylistId>,
        /// The item (`None` = the playlist's first enabled audio item).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        item: Option<PlaylistItemId>,
    },
    /// Send a message to another device on the network: a UDP datagram or a TCP connection's
    /// text (a switcher, a lighting desk, a projector), or an HTTP request.
    Communication {
        /// How it is sent.
        #[serde(default, skip_serializing_if = "is_default")]
        protocol: CommProtocol,
        /// `host:port` (UDP, TCP) or the URL (`http://` or `https://`, HTTP).
        #[serde(default, skip_serializing_if = "String::is_empty")]
        address: String,
        /// UDP and TCP: the text sent (`\r`, `\n`, `\t`, `\\` and `\xHH` stand for
        /// those bytes). HTTP: the request body (none when empty).
        #[serde(default, skip_serializing_if = "String::is_empty")]
        message: String,
        /// HTTP: the request method.
        #[serde(default, skip_serializing_if = "is_default")]
        method: HttpMethod,
    },
    /// Start or stop recording or streaming (Record / Stream).
    Capture {
        /// What to do (always written; missing reads as [`CaptureOperation::Unknown`], which
        /// does nothing: never a recording nobody asked for).
        #[serde(default)]
        operation: CaptureOperation,
    },
    /// Start a backing track on the sound desk (Vesper Cantor's track player): the track
    /// loaded and played, with the desk's click counted in first when the track has no
    /// count-in of its own. Only ever started by an operator's trigger. An empty name does
    /// nothing (skipped).
    CantorTrack {
        /// The track's folder in the desk's tracks folder.
        #[serde(default, skip_serializing_if = "String::is_empty")]
        track: String,
        /// Count in before it plays (the track's own count-in, else one bar of the desk's
        /// click); `false`: it plays at once.
        #[serde(default = "yes", skip_serializing_if = "is_true")]
        count_in: bool,
    },
    /// An imported action kind this build does not model (skipped at runtime, kept verbatim).
    Unsupported {
        /// Source action type (e.g. `"ACTION_TYPE_COMMUNICATION"`).
        source_type: String,
        /// Verbatim source JSON.
        #[serde(default, skip_serializing_if = "crate::common::is_null")]
        #[cfg_attr(feature = "ts", ts(type = "unknown", optional = nullable))]
        payload: serde_json::Value,
    },
    /// Unknown tag from a newer schema (skipped; lossy, see [`crate::migrate()`]).
    #[serde(other)]
    Unknown,
}

/// Where slides go ([`ActionKind::SlideDestination`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum SlideTarget {
    /// Audience and stage screens.
    #[default]
    All,
    /// Stage screens only.
    StageOnly,
    /// Unknown value (every screen).
    #[serde(other)]
    Unknown,
}

/// How a [`ActionKind::Communication`] is sent.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum CommProtocol {
    /// A TCP connection: connect, send the text, close.
    #[default]
    Tcp,
    /// One UDP datagram.
    Udp,
    /// An HTTP request.
    Http,
    /// Unknown value (not sent).
    #[serde(other)]
    Unknown,
}

/// The method of an HTTP [`ActionKind::Communication`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "UPPERCASE")]
pub enum HttpMethod {
    /// `GET`.
    #[default]
    Get,
    /// `POST`.
    Post,
    /// `PUT`.
    Put,
    /// Unknown value (not sent).
    #[serde(other)]
    Unknown,
}

/// What a [`ActionKind::Capture`] does.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum CaptureOperation {
    /// Start recording (the recording settings' screen and folder).
    StartRecording,
    /// Stop recording.
    StopRecording,
    /// Start a stream.
    StartStream {
        /// The stream target's ID (`None` = every saved target).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        target: Option<String>,
    },
    /// Stop a stream.
    StopStream {
        /// The stream target's ID (`None` = every stream).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        target: Option<String>,
    },
    /// Stop the recording and every stream.
    StopAll,
    /// Unknown tag, or none (skipped).
    #[default]
    #[serde(other)]
    Unknown,
}

/// Timer operations.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum TimerOperation {
    /// Start or resume.
    #[default]
    Start,
    /// Stop (pause).
    Stop,
    /// Reset to the configured value.
    Reset,
    /// Reset, then start.
    Restart,
    /// Set the current value.
    Set {
        /// New value, seconds.
        seconds: f64,
    },
    /// Add to the current value.
    Adjust {
        /// Seconds to add (negative subtracts).
        seconds: f64,
    },
    /// Unknown tag (ignored).
    #[serde(other)]
    Unknown,
}

/// A message token value.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TokenValue {
    /// Token name (as in `${name}`).
    pub name: String,
    /// Text value.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub value: String,
}

/// One stage layout assignment.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct StageAssignment {
    /// Stage screen (`None` = every stage screen).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub screen: Option<Link<ScreenId>>,
    /// Layout to show.
    pub layout: Link<StageLayoutId>,
}

/// What a trigger action triggers.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum TriggerTarget {
    /// First slide of a presentation.
    Presentation {
        /// The presentation.
        presentation: Link<PresentationId>,
    },
    /// An item of a playlist.
    PlaylistItem {
        /// The playlist.
        playlist: Link<PlaylistId>,
        /// The item.
        item: PlaylistItemId,
    },
    /// Unknown tag (ignored).
    #[serde(other)]
    Unknown,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn round(kind: ActionKind, wire: serde_json::Value) {
        assert_eq!(serde_json::to_value(&kind).unwrap(), wire);
        assert_eq!(serde_json::from_value::<ActionKind>(wire).unwrap(), kind);
    }

    #[test]
    fn audio_input_actions_on_the_wire() {
        let id = AudioInputId::new();
        round(
            ActionKind::AudioInput {
                input: Link::to(id),
                on: Some(true),
                level_db: Some(-6.0),
            },
            json!({"type": "audioInput", "input": {"id": id}, "on": true, "levelDb": -6.0}),
        );
        round(
            ActionKind::AudioInput {
                input: Link::to(id),
                on: None,
                level_db: None,
            },
            json!({"type": "audioInput", "input": {"id": id}}),
        );
    }

    #[test]
    fn macro_and_slide_action_kinds_on_the_wire() {
        round(
            ActionKind::SlideDestination {
                target: SlideTarget::StageOnly,
            },
            json!({"type": "slideDestination", "target": "stageOnly"}),
        );
        // Defaults are left out.
        round(
            ActionKind::SlideDestination {
                target: SlideTarget::All,
            },
            json!({"type": "slideDestination"}),
        );
        let bin = MediaBinId::new();
        let item = MediaBinItemId::new();
        round(
            ActionKind::MediaPlaylist {
                bin: Link::to(bin),
                item: Some(item),
            },
            json!({"type": "mediaPlaylist", "bin": {"id": bin.0}, "item": item.0}),
        );
        let pl = PlaylistId::new();
        round(
            ActionKind::AudioPlaylist {
                playlist: Link::named(pl, "Pre-service"),
                item: None,
            },
            json!({"type": "audioPlaylist", "playlist": {"id": pl.0, "name": "Pre-service"}}),
        );
        round(
            ActionKind::Communication {
                protocol: CommProtocol::Udp,
                address: "10.0.0.5:9000".into(),
                message: "GO\\r".into(),
                method: HttpMethod::Get,
            },
            json!({"type": "communication", "protocol": "udp", "address": "10.0.0.5:9000", "message": "GO\\r"}),
        );
        round(
            ActionKind::Communication {
                protocol: CommProtocol::Http,
                address: "http://example.invalid/go".into(),
                message: String::new(),
                method: HttpMethod::Post,
            },
            json!({"type": "communication", "protocol": "http", "address": "http://example.invalid/go", "method": "POST"}),
        );
        round(
            ActionKind::Capture {
                operation: CaptureOperation::StartRecording,
            },
            json!({"type": "capture", "operation": {"type": "startRecording"}}),
        );
        // No operation: nothing (not a recording).
        let k: ActionKind = serde_json::from_value(json!({"type": "capture"})).unwrap();
        assert_eq!(
            k,
            ActionKind::Capture {
                operation: CaptureOperation::Unknown
            }
        );
        round(
            ActionKind::Capture {
                operation: CaptureOperation::StopStream {
                    target: Some("t1".into()),
                },
            },
            json!({"type": "capture", "operation": {"type": "stopStream", "target": "t1"}}),
        );
        round(
            ActionKind::CantorTrack {
                track: "Song A".into(),
                count_in: true,
            },
            json!({"type": "cantorTrack", "track": "Song A"}),
        );
        round(
            ActionKind::CantorTrack {
                track: "Song A".into(),
                count_in: false,
            },
            json!({"type": "cantorTrack", "track": "Song A", "countIn": false}),
        );
        // Values from a newer version read as unknown, never as an error.
        let k: ActionKind = serde_json::from_value(json!({
            "type": "communication", "protocol": "serial", "method": "PATCH"
        }))
        .unwrap();
        assert!(matches!(
            k,
            ActionKind::Communication {
                protocol: CommProtocol::Unknown,
                method: HttpMethod::Unknown,
                ..
            }
        ));
        let k: ActionKind =
            serde_json::from_value(json!({"type": "capture", "operation": {"type": "pause"}}))
                .unwrap();
        assert_eq!(
            k,
            ActionKind::Capture {
                operation: CaptureOperation::Unknown
            }
        );
    }
}
