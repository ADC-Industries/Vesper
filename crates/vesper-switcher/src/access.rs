//! What each of the switcher's requests needs of whoever asks: the table the server checks
//! before it passes a request on ([`crate::api`] checks nobody). Reads: any paired
//! client; the two sockets: operators. Show time (switching, moving cameras, going live,
//! faders), scenes and titles: operators. Setting up: admins. Changes are audited
//! (`transept.*`), but for what a show does many times: moves, switching, layers shown and
//! hidden, faders, stepping through a rundown. Never a stream key or a URL.
//!
//! Recording and streaming a Vesper screen (`/streaming…`, `/recording/…`): starting and stopping
//! (a split and removing a target, which ends its stream, too): operators, audited (`screen.*`).
//! Their settings and targets: any paired client, not audited, as the rest of a show's.

use axum::http::Method;
use protocol::{
    ApiError, ErrorCode, PutTranseptCamera, PutTranseptDestination, PutTranseptInput,
    PutTranseptRundown, PutTranseptScene, SiteRole, TranseptInputSource,
};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
pub use vesper_core::passed::Need;

const GET: Method = Method::GET;
const POST: Method = Method::POST;
const PUT: Method = Method::PUT;
const PATCH: Method = Method::PATCH;
const DELETE: Method = Method::DELETE;

const VIDEO: &str = "/transept/video";
const MONITOR: &str = "/transept/sound/monitor";

/// The switcher's routes under `/api/v1`, each with its methods.
pub const ROUTES: &[(&str, &[Method])] = &[
    ("/transept", &[GET, PUT]),
    ("/transept/restart", &[POST]),
    ("/transept/cameras", &[GET, POST]),
    ("/transept/cameras/{id}", &[GET, PUT, DELETE]),
    ("/transept/cameras/{id}/move", &[POST]),
    ("/transept/cameras/{id}/presets/{n}", &[PUT]),
    ("/transept/cameras/{id}/presets/{n}/recall", &[POST]),
    ("/transept/cameras/{id}/presets/{n}/store", &[POST]),
    ("/transept/preview", &[POST]),
    ("/transept/program", &[POST]),
    ("/transept/cut", &[POST]),
    ("/transept/take", &[POST]),
    ("/transept/tbar", &[POST]),
    ("/transept/ftb", &[POST]),
    ("/transept/transition", &[PUT]),
    ("/transept/format", &[PUT]),
    ("/transept/inputs", &[GET, POST]),
    ("/transept/inputs/{id}", &[GET, PUT, DELETE]),
    ("/transept/inputs/{id}/text", &[PUT]),
    ("/transept/fonts", &[GET]),
    ("/transept/scenes", &[GET, POST]),
    ("/transept/scenes/{id}", &[GET, PUT, DELETE]),
    ("/transept/scenes/{id}/duplicate", &[POST]),
    ("/transept/scenes/{id}/layers/{layer}/visible", &[POST]),
    ("/transept/scenes/{id}/vertical", &[PUT]),
    ("/transept/scenes/{id}/thumbnail", &[GET]),
    ("/transept/scene-order", &[PUT]),
    ("/transept/global-layers", &[GET, POST]),
    ("/transept/global-layers/{id}", &[PUT, DELETE]),
    ("/transept/global-layers/{id}/visible", &[POST]),
    ("/transept/multiview", &[PUT]),
    ("/transept/rundowns", &[GET, POST]),
    ("/transept/rundowns/{id}", &[GET, PUT, DELETE]),
    ("/transept/rundowns/{id}/duplicate", &[POST]),
    ("/transept/rundowns/{id}/item-order", &[PUT]),
    ("/transept/rundown", &[GET, PUT]),
    ("/transept/rundown/go", &[POST]),
    ("/transept/rundown/next", &[POST]),
    ("/transept/rundown/previous", &[POST]),
    ("/transept/captions", &[GET, PUT]),
    ("/transept/captions/on", &[PUT]),
    ("/transept/captions/line", &[POST]),
    ("/transept/vertical", &[GET, PUT]),
    ("/transept/vertical/transition", &[PUT]),
    ("/transept/vertical/preview", &[POST]),
    ("/transept/vertical/program", &[POST]),
    ("/transept/vertical/cut", &[POST]),
    ("/transept/vertical/take", &[POST]),
    ("/transept/sound", &[GET]),
    ("/transept/sound/sources", &[PUT]),
    ("/transept/sound/sources/{id}", &[PATCH]),
    ("/transept/sound/master", &[PATCH]),
    ("/transept/sound/cantor-vertical-bus", &[PUT]),
    ("/transept/sound/output-limiter", &[PUT]),
    (MONITOR, &[GET]),
    ("/transept/streams", &[GET]),
    ("/transept/streams/status", &[GET]),
    ("/transept/streams/destinations", &[POST]),
    ("/transept/streams/destinations/{id}", &[PUT, DELETE]),
    ("/transept/streams/live", &[POST]),
    ("/transept/streams/stop", &[POST]),
    ("/transept/recording/settings", &[PUT]),
    ("/transept/recording/start", &[POST]),
    ("/transept/recording/stop", &[POST]),
    ("/transept/recording/pause", &[POST]),
    ("/transept/recordings", &[GET]),
    (VIDEO, &[GET]),
    ("/streaming", &[GET]),
    ("/streaming/status", &[GET]),
    ("/streaming/recording", &[PUT]),
    ("/streaming/targets", &[POST]),
    ("/streaming/targets/{id}", &[PUT, DELETE]),
    ("/streaming/targets/{id}/start", &[POST]),
    ("/streaming/targets/{id}/stop", &[POST]),
    ("/recording/start", &[POST]),
    ("/recording/stop", &[POST]),
    ("/recording/split", &[POST]),
];

/// Whether the request sets up recording and streaming a Vesper screen, and neither starts nor
/// ends anything.
fn sets_up_screens(method: &Method, route: &str) -> bool {
    matches!(
        (method.as_str(), route),
        ("PUT", "/streaming/recording" | "/streaming/targets/{id}")
            | ("POST", "/streaming/targets")
    )
}

/// Whether `route` (as [`ROUTES`] names it) is a WebSocket: who opened one is checked again
/// while it is open ([`vesper_core::passed::Sockets::end`]).
pub fn is_socket(route: &str) -> bool {
    matches!(route, VIDEO | MONITOR)
}

/// Whether a request on `route` makes something the server gives the ID of
/// ([`vesper_core::passed::Caller::new_id`]), so that the audit names it.
fn makes(route: &str) -> bool {
    matches!(
        route,
        "/transept/cameras"
            | "/transept/inputs"
            | "/transept/scenes"
            | "/transept/scenes/{id}/duplicate"
            | "/transept/rundowns"
            | "/transept/rundowns/{id}/duplicate"
    )
}

/// The ID for what `method` on `route` makes (`None`: nothing of ours to name).
pub fn new_id(method: &Method, route: &str) -> Option<String> {
    (*method == POST && makes(route)).then(|| uuid::Uuid::new_v4().to_string())
}

/// A request as the table is asked about it.
#[derive(Clone, Copy, Debug)]
pub struct Asked<'a> {
    pub method: &'a Method,
    /// As [`ROUTES`] names it.
    pub route: &'a str,
    /// The values in its path.
    pub params: &'a [&'a str],
    pub body: &'a [u8],
    /// The ID of what it makes ([`new_id`]).
    pub new_id: &'a str,
}

/// What a request needs, and what goes with it.
#[derive(Clone, Debug, PartialEq)]
pub struct Needs {
    pub need: Need,
    /// It is let through for titles only: the switcher checks that again as it does it.
    pub titles_only: bool,
}

/// A JSON body.
pub(super) fn body_of<T: DeserializeOwned>(body: &[u8]) -> Result<T, ApiError> {
    vesper_core::http::parse_body(body).map_err(|e| e.0)
}

/// A body that may be empty (its default then).
pub(super) fn optional<T: DeserializeOwned + Default>(body: &[u8]) -> Result<T, ApiError> {
    if body.iter().all(u8::is_ascii_whitespace) {
        Ok(T::default())
    } else {
        body_of(body)
    }
}

/// The number of a preset in a path.
pub(super) fn preset_no(s: &str) -> Result<u8, ApiError> {
    s.parse::<u8>()
        .ok()
        .filter(|n| (1..=protocol::TRANSEPT_PRESETS).contains(n))
        .ok_or_else(|| {
            ApiError::new(
                ErrorCode::BadRequest,
                format!("presets are numbered 1–{}", protocol::TRANSEPT_PRESETS),
            )
        })
}

/// The number of a layer in a path (`what`: whose).
pub(super) fn layer_no(s: &str, what: &str) -> Result<u32, ApiError> {
    s.parse::<u32>()
        .ok()
        .filter(|n| *n > 0)
        .ok_or_else(|| ApiError::new(ErrorCode::BadRequest, format!("{what} is a number from 1")))
}

fn title(s: &TranseptInputSource) -> bool {
    matches!(s, TranseptInputSource::Title { .. })
}

/// What `asked` needs; `400` for a body or a number it can't take (told before who asks is
/// checked). Titles are the collection's documents, operators' to change; any other input (or
/// a title made into one, or one that isn't there) is an admin's: `is_title` says whether an
/// input is a title now. A request this table doesn't know is refused, never let through.
pub fn need(asked: Asked<'_>, is_title: impl FnOnce(&str) -> bool) -> Result<Needs, ApiError> {
    use SiteRole::{Admin, Operator};
    let Asked {
        method,
        route,
        params,
        body,
        new_id,
    } = asked;
    let id = params.first().copied().unwrap_or_default();
    let second = params.get(1).copied().unwrap_or_default();
    let mut titles_only = false;
    let mut titles = |yes: bool| {
        titles_only = yes;
        if yes { Operator } else { Admin }
    };
    /// Audited.
    const TOLD: bool = true;
    /// Only a refusal is: a show does it many times.
    const OFTEN: bool = false;
    let (role, action, detail, audited) = match (method.as_str(), route) {
        ("GET", VIDEO) => (Operator, "transept.video", json!({}), OFTEN),
        ("GET", MONITOR) => (Operator, "transept.monitor", json!({}), OFTEN),
        (_, r)
            if ROUTES.iter().any(|(k, m)| *k == r && m.contains(method))
                && (*method == GET || sets_up_screens(method, r)) =>
        {
            return Ok(Needs {
                need: Need::Nothing,
                titles_only: false,
            });
        }

        // The engine and its cameras.
        ("PUT", "/transept") => {
            let b: protocol::PutTransept = body_of(body)?;
            (
                Admin,
                "transept.settings",
                json!({"enabled": b.enabled}),
                TOLD,
            )
        }
        ("POST", "/transept/restart") => (Admin, "transept.restart", json!({}), TOLD),
        ("POST", "/transept/cameras") => {
            let d = camera(new_id, body)?;
            (Admin, "transept.camera.add", d, TOLD)
        }
        ("PUT", "/transept/cameras/{id}") => {
            (Admin, "transept.camera.update", camera(id, body)?, TOLD)
        }
        ("DELETE", "/transept/cameras/{id}") => {
            (Admin, "transept.camera.remove", json!({"camera": id}), TOLD)
        }
        ("POST", "/transept/cameras/{id}/move") => {
            let m: protocol::CameraMove = body_of(body)?;
            let d = json!({"camera": id, "move": m});
            (Operator, "transept.camera.move", d, OFTEN)
        }
        ("POST", "/transept/cameras/{id}/presets/{n}/recall") => {
            let d = json!({"camera": id, "preset": preset_no(second)?});
            if !body.is_empty() {
                body_of::<protocol::RecallPreset>(body)?;
            }
            (Operator, "transept.preset.recall", d, OFTEN)
        }
        ("POST", "/transept/cameras/{id}/presets/{n}/store") => {
            let d = json!({"camera": id, "preset": preset_no(second)?});
            (Operator, "transept.preset.store", d, TOLD)
        }
        ("PUT", "/transept/cameras/{id}/presets/{n}") => {
            let n = preset_no(second)?;
            let b: protocol::RenamePreset = body_of(body)?;
            let d = json!({"camera": id, "preset": n, "name": b.name});
            (Operator, "transept.preset.rename", d, TOLD)
        }

        // Switching.
        ("POST", "/transept/preview") => (Operator, "transept.preview", bus(body)?, OFTEN),
        ("POST", "/transept/program") => (Operator, "transept.program", bus(body)?, OFTEN),
        ("POST", "/transept/cut") => (Operator, "transept.cut", json!({}), OFTEN),
        ("POST", "/transept/take") => (Operator, "transept.take", json!({}), OFTEN),
        ("POST", "/transept/tbar") => {
            let b: protocol::TbarMove = body_of(body)?;
            let d = json!({"position": b.position, "release": b.release});
            (Operator, "transept.tbar", d, OFTEN)
        }
        ("POST", "/transept/ftb") => {
            let b = fade(body)?;
            (Operator, "transept.ftb", json!({"on": b.on}), OFTEN)
        }
        ("PUT", "/transept/transition") => {
            let b: protocol::TranseptTransition = body_of(body)?;
            (Operator, "transept.transition", json!(b), TOLD)
        }
        ("PUT", "/transept/format") => {
            let b: protocol::PutTranseptFormat = body_of(body)?;
            (Admin, "transept.format", json!(b), TOLD)
        }

        // The library.
        ("POST", "/transept/inputs") => {
            let b: PutTranseptInput = body_of(body)?;
            let role = titles(title(&b.source));
            (role, "transept.input.add", input(new_id, &b), TOLD)
        }
        ("PUT", "/transept/inputs/{id}") => {
            let b: PutTranseptInput = body_of(body)?;
            let role = titles(title(&b.source) && is_title(id));
            (role, "transept.input.update", input(id, &b), TOLD)
        }
        ("DELETE", "/transept/inputs/{id}") => {
            let role = titles(is_title(id));
            (role, "transept.input.remove", json!({"input": id}), TOLD)
        }
        ("PUT", "/transept/inputs/{id}/text") => {
            let b: protocol::PutTitleText = body_of(body)?;
            let d = json!({"input": id, "text": b.text, "subtext": b.subtext});
            (Operator, "transept.title.text", d, TOLD)
        }
        ("POST", "/transept/scenes") => {
            (Operator, "transept.scene.add", scene(new_id, body)?, TOLD)
        }
        ("PUT", "/transept/scenes/{id}") => {
            (Operator, "transept.scene.update", scene(id, body)?, TOLD)
        }
        ("DELETE", "/transept/scenes/{id}") => (
            Operator,
            "transept.scene.remove",
            json!({"scene": id}),
            TOLD,
        ),
        ("POST", "/transept/scenes/{id}/duplicate") => {
            let d = json!({"scene": new_id, "from": id});
            (Operator, "transept.scene.add", d, TOLD)
        }
        ("PUT", "/transept/scene-order") => {
            let b: protocol::SceneOrder = body_of(body)?;
            (
                Operator,
                "transept.scene.order",
                json!({"scenes": b.scenes}),
                TOLD,
            )
        }
        ("POST", "/transept/scenes/{id}/layers/{layer}/visible") => {
            let layer = layer_no(second, "a layer")?;
            let b: protocol::LayerVisible = body_of(body)?;
            let d = json!({"scene": id, "layer": layer, "on": b.on});
            (Operator, "transept.scene.layer", d, OFTEN)
        }
        ("PUT", "/transept/scenes/{id}/vertical") => {
            let b: protocol::PutVerticalFraming = body_of(body)?;
            let d = json!({"scene": id, "layers": b.layers.as_ref().map(Vec::len)});
            (Operator, "transept.scene.vertical", d, TOLD)
        }
        ("POST", "/transept/global-layers") => {
            let b: protocol::SceneLayer = body_of(body)?;
            (Admin, "transept.global.add", json!({"layer": b}), TOLD)
        }
        ("PUT", "/transept/global-layers/{id}") => {
            let n = layer_no(id, "a global layer")?;
            let b: protocol::SceneLayer = body_of(body)?;
            (
                Admin,
                "transept.global.update",
                json!({"id": n, "layer": b}),
                TOLD,
            )
        }
        ("DELETE", "/transept/global-layers/{id}") => {
            let n = layer_no(id, "a global layer")?;
            (Admin, "transept.global.remove", json!({"id": n}), TOLD)
        }
        ("POST", "/transept/global-layers/{id}/visible") => {
            let n = layer_no(id, "a global layer")?;
            let b: protocol::LayerVisible = body_of(body)?;
            (
                Operator,
                "transept.global.visible",
                json!({"id": n, "on": b.on}),
                OFTEN,
            )
        }
        ("PUT", "/transept/multiview") => {
            let b: protocol::PutMultiviewLayout = body_of(body)?;
            (Admin, "transept.multiview", json!(b), TOLD)
        }

        // Rundowns.
        ("POST", "/transept/rundowns") => {
            (Admin, "transept.rundown.add", rundown(new_id, body)?, TOLD)
        }
        ("PUT", "/transept/rundowns/{id}") => {
            (Admin, "transept.rundown.update", rundown(id, body)?, TOLD)
        }
        ("DELETE", "/transept/rundowns/{id}") => (
            Admin,
            "transept.rundown.remove",
            json!({"rundown": id}),
            TOLD,
        ),
        ("POST", "/transept/rundowns/{id}/duplicate") => {
            let d = json!({"rundown": new_id, "from": id});
            (Admin, "transept.rundown.add", d, TOLD)
        }
        ("PUT", "/transept/rundowns/{id}/item-order") => {
            let b: protocol::RundownItemOrder = body_of(body)?;
            let d = json!({"rundown": id, "items": b.items});
            (Admin, "transept.rundown.order", d, TOLD)
        }
        ("PUT", "/transept/rundown") => {
            let b: protocol::PutActiveRundown = body_of(body)?;
            let d = json!({"rundown": b.rundown});
            (Operator, "transept.rundown.active", d, OFTEN)
        }
        ("POST", "/transept/rundown/go") => {
            let b: protocol::GoToItem = body_of(body)?;
            (
                Operator,
                "transept.rundown.go",
                json!({"item": b.item}),
                OFTEN,
            )
        }
        ("POST", "/transept/rundown/next") => (Operator, "transept.rundown.next", json!({}), OFTEN),
        ("POST", "/transept/rundown/previous") => {
            (Operator, "transept.rundown.previous", json!({}), OFTEN)
        }

        // Captions (what is typed is never audited).
        ("PUT", "/transept/captions") => {
            let b: protocol::TranseptCaptions = body_of(body)?;
            (Admin, "transept.captions.set", json!(b), TOLD)
        }
        ("PUT", "/transept/captions/on") => {
            let b: protocol::PutTranseptCaptionsOn = body_of(body)?;
            (Operator, "transept.captions.on", json!({"on": b.on}), TOLD)
        }
        ("POST", "/transept/captions/line") => {
            let b: protocol::TranseptCaptionLine = body_of(body)?;
            let d = json!({"chars": b.text.chars().count()});
            (Operator, "transept.captions.line", d, OFTEN)
        }

        // The vertical version.
        ("PUT", "/transept/vertical") => {
            let b: protocol::PutTranseptVertical = body_of(body)?;
            (Admin, "transept.vertical", json!(b), TOLD)
        }
        ("PUT", "/transept/vertical/transition") => {
            let b: protocol::TranseptTransition = body_of(body)?;
            (Operator, "transept.vertical.transition", json!(b), TOLD)
        }
        ("POST", "/transept/vertical/preview") => {
            (Operator, "transept.vertical.preview", bus(body)?, OFTEN)
        }
        ("POST", "/transept/vertical/program") => {
            (Operator, "transept.vertical.program", bus(body)?, OFTEN)
        }
        ("POST", "/transept/vertical/cut") => (Operator, "transept.vertical.cut", json!({}), OFTEN),
        ("POST", "/transept/vertical/take") => {
            (Operator, "transept.vertical.take", json!({}), OFTEN)
        }

        // The stream's sound.
        ("PUT", "/transept/sound/sources") => {
            let b: protocol::PutTranseptSoundSources = body_of(body)?;
            let list: Vec<Value> = b
                .sources
                .iter()
                .map(|s| json!({"kind": s.kind, "target": s.target}))
                .collect();
            (
                Admin,
                "transept.sound.sources",
                json!({"sources": list}),
                TOLD,
            )
        }
        ("PUT", "/transept/sound/cantor-vertical-bus") => {
            let b: protocol::PutTranseptCantorVerticalBus = body_of(body)?;
            let d = json!({"bus": b.bus});
            (Admin, "transept.sound.cantorVerticalBus", d, TOLD)
        }
        ("PUT", "/transept/sound/output-limiter") => {
            let b: protocol::OutputLimiter = body_of(body)?;
            (Admin, "transept.sound.outputLimiter", json!(b), TOLD)
        }
        ("PATCH", "/transept/sound/sources/{id}") => {
            body_of::<protocol::PatchTranseptSoundLevel>(body)?;
            (
                Operator,
                "transept.sound.level",
                json!({"source": id}),
                OFTEN,
            )
        }
        ("PATCH", "/transept/sound/master") => {
            body_of::<protocol::PatchTranseptSoundLevel>(body)?;
            (
                Operator,
                "transept.sound.level",
                json!({"source": "master"}),
                OFTEN,
            )
        }

        // Streams and the recording.
        ("POST", "/transept/streams/destinations") => {
            let d = destination("", body)?;
            (Admin, "transept.stream.destination.add", d, TOLD)
        }
        ("PUT", "/transept/streams/destinations/{id}") => {
            let d = destination(id, body)?;
            (Admin, "transept.stream.destination.update", d, TOLD)
        }
        ("DELETE", "/transept/streams/destinations/{id}") => (
            Admin,
            "transept.stream.destination.remove",
            json!({"id": id}),
            TOLD,
        ),
        ("POST", "/transept/streams/live") => {
            let b: protocol::TranseptGoLive = optional(body)?;
            (Operator, "transept.stream.live", json!(b), TOLD)
        }
        ("POST", "/transept/streams/stop") => {
            let b: protocol::TranseptGoLive = optional(body)?;
            (Operator, "transept.stream.stop", json!(b), TOLD)
        }
        ("PUT", "/transept/recording/settings") => {
            let b: protocol::TranseptRecordingSettings = body_of(body)?;
            (Admin, "transept.recording.settings", json!(b), TOLD)
        }
        ("POST", "/transept/recording/start") => {
            (Operator, "transept.recording.start", json!({}), TOLD)
        }
        ("POST", "/transept/recording/stop") => {
            (Operator, "transept.recording.stop", json!({}), TOLD)
        }
        ("POST", "/transept/recording/pause") => {
            let b: protocol::TranseptPause = body_of(body)?;
            (Operator, "transept.recording.pause", json!(b), TOLD)
        }

        // Recording and streaming a Vesper screen.
        ("POST", "/recording/start") => {
            let b: protocol::StartGateway = optional(body)?;
            (Operator, "screen.recording.start", json!(b), TOLD)
        }
        ("POST", "/recording/stop") => (Operator, "screen.recording.stop", json!({}), TOLD),
        ("POST", "/recording/split") => (Operator, "screen.recording.split", json!({}), TOLD),
        ("POST", "/streaming/targets/{id}/start") => {
            let b: protocol::StartGateway = optional(body)?;
            let d = json!({"target": id, "screen": b.screen});
            (Operator, "screen.stream.start", d, TOLD)
        }
        ("POST", "/streaming/targets/{id}/stop") => {
            (Operator, "screen.stream.stop", json!({"target": id}), TOLD)
        }
        ("DELETE", "/streaming/targets/{id}") => (
            Operator,
            "screen.stream.target.remove",
            json!({"target": id}),
            TOLD,
        ),
        _ => {
            return Err(ApiError::new(
                ErrorCode::NotFound,
                format!("no route {method} {route}"),
            ));
        }
    };
    Ok(Needs {
        need: Need::Role {
            role,
            action,
            detail,
            audited,
        },
        titles_only,
    })
}

/// `POST /transept/ftb`'s body, which may be absent.
pub(super) fn fade(body: &[u8]) -> Result<protocol::FadeToBlack, ApiError> {
    if body.is_empty() {
        Ok(protocol::FadeToBlack::default())
    } else {
        body_of(body)
    }
}

// ---- what the audit keeps ----

/// A camera's settings (no secrets in them).
fn camera(id: &str, body: &[u8]) -> Result<Value, ApiError> {
    let b: PutTranseptCamera = body_of(body)?;
    Ok(
        json!({"camera": id, "name": b.name, "model": b.model, "source": b.source, "keepConnected": b.keep_connected, "control": b.control}),
    )
}

fn bus(body: &[u8]) -> Result<Value, ApiError> {
    let b: protocol::PutBus = body_of(body)?;
    Ok(json!({"scene": b.scene}))
}

fn input(id: &str, b: &PutTranseptInput) -> Value {
    json!({"input": id, "name": b.name, "source": b.source})
}

/// A scene's name and layers.
fn scene(id: &str, body: &[u8]) -> Result<Value, ApiError> {
    let b: PutTranseptScene = body_of(body)?;
    Ok(json!({"scene": id, "name": b.name, "layers": b.layers}))
}

/// A rundown's name, date and how many items.
fn rundown(id: &str, body: &[u8]) -> Result<Value, ApiError> {
    let b: PutTranseptRundown = body_of(body)?;
    Ok(json!({"rundown": id, "name": b.name, "date": b.date, "items": b.items.len()}))
}

/// A destination: never its URL or key.
fn destination(id: &str, body: &[u8]) -> Result<Value, ApiError> {
    let b: PutTranseptDestination = body_of(body)?;
    Ok(json!({"id": id, "name": b.name, "service": b.service, "keyChanged": b.key.is_some()}))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asked(
        method: &Method,
        route: &str,
        params: &[&str],
        body: Value,
    ) -> Result<Needs, ApiError> {
        let body = body.to_string();
        need(
            Asked {
                method,
                route,
                params,
                body: body.as_bytes(),
                new_id: "new",
            },
            |id| id == "title",
        )
    }

    fn parts(n: Needs) -> (SiteRole, &'static str, Value, bool, bool) {
        match n.need {
            Need::Role {
                role,
                action,
                detail,
                audited,
            } => (role, action, detail, audited, n.titles_only),
            Need::Nothing => panic!("needs nothing"),
        }
    }

    /// Reads need nothing, the sockets an operator, and no change of Transept's is let through
    /// unchecked.
    #[test]
    fn every_route_is_in_the_table() {
        for (route, methods) in ROUTES {
            for m in *methods {
                let r = asked(m, route, &["1", "1"], json!({}));
                match (m.as_str(), is_socket(route)) {
                    ("GET", false) => assert_eq!(r.unwrap().need, Need::Nothing, "{route}"),
                    (_, false) if sets_up_screens(m, route) => {
                        assert_eq!(r.unwrap().need, Need::Nothing, "{m} {route}");
                    }
                    ("GET", true) => {
                        let (role, _, _, audited, _) = parts(r.unwrap());
                        assert_eq!((role, audited), (SiteRole::Operator, false), "{route}");
                    }
                    // (Many a body needs more than nothing: that is told, not "no route".)
                    _ => match r {
                        Ok(n) => assert_ne!(n.need, Need::Nothing, "{m} {route}"),
                        Err(e) => assert_eq!(e.code, ErrorCode::BadRequest, "{m} {route}"),
                    },
                }
            }
        }
        for (m, r) in [
            (Method::POST, "/transept"),
            (Method::GET, "/transept/else"),
            (Method::GET, "/transept/cut"),
            (Method::GET, "/recording/start"),
            (Method::POST, "/streaming/else"),
        ] {
            assert_eq!(
                asked(&m, r, &[], json!({})).unwrap_err().code,
                ErrorCode::NotFound
            );
        }
    }

    /// What starts or ends a screen's recording or stream is an operator's, and audited.
    #[test]
    fn a_screens_recording_and_streams_are_the_operators() {
        for (m, route, action) in [
            (POST, "/recording/start", "screen.recording.start"),
            (POST, "/recording/stop", "screen.recording.stop"),
            (POST, "/recording/split", "screen.recording.split"),
            (POST, "/streaming/targets/{id}/start", "screen.stream.start"),
            (POST, "/streaming/targets/{id}/stop", "screen.stream.stop"),
            (
                DELETE,
                "/streaming/targets/{id}",
                "screen.stream.target.remove",
            ),
        ] {
            let n = parts(asked(&m, route, &["t"], json!({})).unwrap());
            assert_eq!((n.0, n.1, n.3), (SiteRole::Operator, action, true));
            assert_eq!(n.2["target"] == "t", route.contains("{id}"), "{route}");
        }
    }

    /// An operator changes titles, and nothing but titles.
    #[test]
    fn titles_are_the_operators() {
        let put = |id: &str, source: Value| {
            let b = json!({"name": "A", "source": source});
            let (role, _, _, _, only) =
                parts(asked(&PUT, "/transept/inputs/{id}", &[id], b).unwrap());
            (role, only)
        };
        let words = json!({"kind": "title", "title": {"text": "Welcome"}});
        let colour = json!({"kind": "colour", "colour": "#000000"});
        let (operator, admin) = ((SiteRole::Operator, true), (SiteRole::Admin, false));
        assert_eq!(put("title", words.clone()), operator);
        // A title made into something else, something else made into a title.
        assert_eq!(put("title", colour), admin);
        assert_eq!(put("camera", words.clone()), admin);
        let remove = |id: &str| {
            let n = asked(&DELETE, "/transept/inputs/{id}", &[id], json!({})).unwrap();
            let (role, _, _, _, only) = parts(n);
            (role, only)
        };
        assert_eq!((remove("title"), remove("camera")), (operator, admin));
        let b = json!({"name": "A", "source": words});
        let n = parts(asked(&POST, "/transept/inputs", &[], b).unwrap());
        assert_eq!((n.0, n.4), operator);
        assert_eq!(n.2["input"], "new");
    }

    /// The audit names what was made, and never a stream key or its URL.
    #[test]
    fn the_audit_says_what_not_the_secrets() {
        let b = json!({
            "name": "YouTube", "service": "youTube",
            "url": "rtmp://192.0.2.5/live", "key": "made-up-key",
        });
        let n = parts(asked(&POST, "/transept/streams/destinations", &[], b).unwrap());
        assert_eq!(
            (n.0, n.1, n.3),
            (SiteRole::Admin, "transept.stream.destination.add", true)
        );
        let detail = n.2.to_string();
        assert!(detail.contains("keyChanged\":true"), "{detail}");
        assert!(
            !detail.contains("made-up") && !detail.contains("192.0.2.5"),
            "{detail}"
        );
        let n = parts(asked(&POST, "/transept/scenes/{id}/duplicate", &["a"], json!({})).unwrap());
        assert_eq!(n.2, json!({"scene": "new", "from": "a"}));
        assert!(new_id(&POST, "/transept/cameras").is_some());
        assert!(new_id(&GET, "/transept/cameras").is_none());
        assert!(new_id(&POST, "/transept/cut").is_none());
    }
}
