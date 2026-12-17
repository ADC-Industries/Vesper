//! `/cantor…`: Vesper Cantor, the mixing desk in this server ([`crate::cantor`]). Reads: any
//! paired client. Commands: operators mix (faders, mutes, solos, processing, sends, snapshot
//! recalls, talkback), admins set up (routing, the desk's settings and clock, endpoints,
//! safes, saving and deleting snapshots); see [`crate::cantor::commands`]. The setting:
//! admins. The setting and every admin command are audited (`cantor.*`); the operators'
//! commands are not (a fader moves many times a second).
//!
//! | Route | |
//! |---|---|
//! | `GET   /cantor` | `CantorState`: the setting, the engine and the desk's state |
//! | `PUT   /cantor` | `PutCantor {enabled, block?}` (admins): saved, the desk started or stopped (or restarted with a new block size) → `CantorState`; `400` a block size not in `CANTOR_BLOCKS` |
//! | `PATCH /cantor` | `PatchCantor {commands}` (the role the commands need) → `CantorState`; `400` a command it doesn't take or the desk refused, `409` while off, `503` while the desk doesn't run |
//! | `GET   /cantor/sources` | `CantorSources`: the IDN audio sources the desk can take, its own receiver and the routes onto it, from the engine's routing data (Config; operators read) |
//! | `GET   /cantor/plugins[?rescan=1]` | the plugins on this machine (`rescan`: admins) |
//! | `GET   /cantor/plugin-params?channel=N&index=I` (or `bus=B`, `fx=K`) | a plugin's parameters |
//! | `GET   /cantor/meters` | WebSocket (operators, the video socket's sign-in): binary meter frames about 20 a second; text `CantorMetersRequest` adds a channel's spectrum |
//! | `GET   /cantor/headphones` | WebSocket (operators, the same sign-in): the desk's headphone bus as binary `TranseptMonitorHeader` + 16-bit stereo PCM chunks, as Transept's monitor; with `?format=idn` no sound but text `CantorHeadphonesMessage`s: the desk's IDN source and the two channels carrying the bus, for a PC that receives it as IDN media |
//! | `GET   /cantor/recordings` | `CantorRecordings`: the desk's multitrack recordings, newest first, the one being made first (`growing`); where new ones go (the media library or the desk's folder) |
//! | `GET   /cantor/peaks?recording=NAME[&track=N][&points=P]` | `CantorPeaks`: a recording's waveform, one track (its channel) or every track together, about `P` points (default 1000); `404` no such recording or track |
//! | `PATCH /cantor/recordings/{name}` | `PatchCantorRecording {title}` (operators): a recording in the media library renamed (its title) → `CantorRecordings`; `409` one in the desk's own folder |
//! | `DELETE /cantor/recordings/{name}` | (operators, audited) a recording in the media library deleted (into its trash) → `CantorRecordings`; `409` while being made or in the soundcheck, or in the desk's own folder |
//! | `POST  /cantor/markers` | `PostCantorMarker {name?, color?, agoMs?}` (operators): a marker in the recording being made, now less `agoMs` → `CantorMarker`; `409` while not recording |
//! | `POST  /cantor/recordings/{name}/markers` | `CantorMarkerChange {at, name?, color?}` (operators): a marker added to a recording → `CantorRecordings`; `400` past its end |
//! | `PATCH /cantor/recordings/{name}/markers/{id}` | `CantorMarkerChange` (operators): renamed, recoloured, moved → `CantorRecordings`; `DELETE` deletes it; `404` no such marker |
//! | `GET   /cantor/tracks` | `CantorTracks`: the track player's tracks in the desk's tracks folder |
//! | `PUT   /cantor/tracks/{folder}/files/{file}` | (operators, audited) the raw WAV, streamed (at most `CANTOR_MAX_STEM_BYTES`): a stem of a track, its folder made when new → `CantorTracks`; `400` not a WAV |
//! | `PUT   /cantor/tracks/{folder}` | `PutCantorTrack` (operators, audited): its `track.json` written → `CantorTracks`; `DELETE` deletes the track's folder (`409` while in the player's set list) |
//! | `GET   /cantor/surfaces` | `CantorSurfaces` (admins): the control surfaces (Mackie Control over MIDI, OSC over UDP) as set and running, who is on the OSC port (`osc.clients`, `osc.refused`), and this machine's MIDI ports |
//! | `PUT   /cantor/surfaces` | `PutCantorSurfaces {rev?, mackie?, osc?}` (admins, audited): kept and applied to the running desk → `CantorSurfaces`; `400` a setting it can't take; `409` `rev` given and the setting changed since that read |
//! | `GET   /cantor/voice` | `CantorVoice`: the musicians' phones, the talkback channel, its desk channel and sends ([`crate::cantor::voice`]) |
//! | `PUT   /cantor/voice/setup` | `PutCantorVoiceSetup` (admins): the talkback channel made or changed in IDN Voice (name, latency mode), its desk channel → `CantorVoice` |
//! | `PUT   /cantor/voice/sends` | `PutCantorVoiceSends` (operators): the phones' channel to aux buses, main, stream (`409` main or stream without `confirm`) → `CantorVoice` |
//! | `POST  /cantor/voice/devices` | (operators) a new phone and its pairing code → `CantorVoicePairing`; `DELETE` removes every phone → `CantorVoice` |
//! | `PATCH /cantor/voice/devices/{id}` | `PatchCantorVoiceDevice` (operators): name, mute, mixes, expiry → `CantorVoice`; `DELETE` removes it |
//! | `POST  /cantor/voice/devices/{id}/archive` | (operators) deactivated (its credential refused, tokens withdrawn), kept → `CantorVoice`; `…/reactivate` the same credential on again → `CantorVoice` (`409` never paired); `…/code` a new pairing code for a pending or archived phone → `CantorVoicePairing` |
//! | `POST  /cantor/voice/enrol` | `CantorVoiceEnrol` (the phone, no key): → `CantorVoiceEnrolled`; `403` a wrong or expired code, `429` too many |
//! | `POST  /cantor/voice/session` | (the phone, `Authorization: Bearer <credential>`) → `CantorVoiceSession`: its tokens (one `iem:a,b,c` desk token for every mix it may use), and where its in-ear receiver reaches the desk (`desk`: the phones' port, the site CA to pin); `401` not a paired phone |
//! | `GET   /cantor/talkback` | WebSocket (operators, the same sign-in; `409` while another PC talks or Cantor is off): the PC sends the talkback microphone as binary chunks of the same shape (1 or 2 channels at 48 kHz), fed on the talkback input, and talk on/off as text (the `talk` command's body, each answered with a `CantorTalkReply`); the socket gone, talk is off |

use super::*;
use axum::extract::RawQuery;
use axum::extract::ws::{CloseFrame, Message, Utf8Bytes, WebSocket, WebSocketUpgrade};
use futures_util::{SinkExt, StreamExt};
use protocol::{
    CANTOR_BLOCKS, CANTOR_MAX_COMMANDS, CANTOR_METERS_PER_SECOND, CantorMetersRequest,
    CantorSources, CantorState, CantorTalkReply, PatchCantor, PutCantor, SiteRole,
};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route("/cantor", get(state).put(put_setting).patch(patch_commands))
        .route("/cantor/sources", get(sources))
        .route("/cantor/plugins", get(plugins))
        .route("/cantor/plugin-params", get(plugin_params))
        .route("/cantor/meters", get(meters))
        .route("/cantor/headphones", get(headphones))
        .route("/cantor/talkback", get(talkback))
        .route("/cantor/recordings", get(recordings))
        .route(
            "/cantor/recordings/{name}",
            axum::routing::patch(recording_rename).delete(recording_delete),
        )
        .route("/cantor/peaks", get(peaks))
        .route("/cantor/markers", post(marker_now))
        .route("/cantor/recordings/{name}/markers", post(marker_add))
        .route(
            "/cantor/recordings/{name}/markers/{id}",
            axum::routing::patch(marker_change).delete(marker_delete),
        )
        .route("/cantor/tracks", get(tracks))
        .route(
            "/cantor/tracks/{folder}",
            axum::routing::put(track_put).delete(track_delete),
        )
        .route(
            "/cantor/tracks/{folder}/files/{file}",
            axum::routing::put(track_file).layer(axum::extract::DefaultBodyLimit::disable()),
        )
        .route("/cantor/surfaces", get(surfaces).put(surfaces_put))
        .route("/cantor/voice", get(voice_state))
        .route("/cantor/voice/setup", axum::routing::put(voice_setup))
        .route("/cantor/voice/sends", axum::routing::put(voice_sends))
        .route(
            "/cantor/voice/devices",
            post(voice_add).delete(voice_remove_all),
        )
        .route(
            "/cantor/voice/devices/{id}",
            axum::routing::patch(voice_patch).delete(voice_remove),
        )
        .route("/cantor/voice/devices/{id}/archive", post(voice_archive))
        .route(
            "/cantor/voice/devices/{id}/reactivate",
            post(voice_reactivate),
        )
        .route("/cantor/voice/devices/{id}/code", post(voice_new_code))
        .route("/cantor/voice/enrol", post(voice_enrol))
        .route("/cantor/voice/session", post(voice_session))
}

/// Checks the role (a refusal is audited), runs `f` off the async threads and audits the
/// outcome when `audited`.
#[allow(clippy::too_many_arguments)]
async fn run<T: Send + 'static>(
    app: &AppState,
    access: &Access,
    peer: SocketAddr,
    role: SiteRole,
    action: &str,
    detail: Value,
    audited: bool,
    f: impl FnOnce(&Arc<crate::cantor::Cantor>, &Shared) -> Result<T, ApiError> + Send + 'static,
) -> Result<T, Error> {
    let actor = crate::codex::api::at_least(app, access, peer, role, action, &detail).await?;
    let sh = app.shared.clone();
    let r = tokio::task::spawn_blocking(move || f(&sh.cantor, &sh))
        .await
        .unwrap_or_else(|e| Err(ApiError::new(ErrorCode::Internal, e.to_string())));
    if audited {
        crate::codex::api::audit(
            app,
            &actor,
            action,
            detail,
            r.as_ref().err().map(|e| e.message.clone()),
        )
        .await;
    }
    r.map_err(Error)
}

async fn state(State(app): State<AppState>) -> ApiResult<CantorState> {
    let sh = app.shared.clone();
    let st = tokio::task::spawn_blocking(move || sh.cantor.state())
        .await
        .map_err(|e| err(ErrorCode::Internal, e.to_string()))?;
    ok(st)
}

async fn put_setting(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    body: Bytes,
) -> ApiResult<CantorState> {
    let b: PutCantor = parse_body(&body)?;
    if let Some(block) = b.block
        && !CANTOR_BLOCKS.contains(&block)
    {
        return Err(Error(ApiError::invalid(
            "block",
            format!("the block size is one of {CANTOR_BLOCKS:?} samples"),
        )));
    }
    let detail = match b.block {
        Some(block) => json!({"enabled": b.enabled, "block": block}),
        None => json!({"enabled": b.enabled}),
    };
    let r = run(
        &app,
        &access,
        peer,
        SiteRole::Admin,
        "cantor.settings",
        detail,
        true,
        move |c, sh| c.set_enabled(b.enabled, b.block, &sh.cantor_discovery()),
    )
    .await?;
    ok(r)
}

/// The site's audio sources (any paired client may read; operators and admins see Config).
async fn sources(State(app): State<AppState>) -> ApiResult<CantorSources> {
    let sh = app.shared.clone();
    let r = tokio::task::spawn_blocking(move || {
        let node = sh.cantor_discovery().node;
        sh.cantor.sources(node.as_deref())
    })
    .await
    .map_err(|e| err(ErrorCode::Internal, e.to_string()))?;
    ok(r)
}

async fn patch_commands(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    body: Bytes,
) -> ApiResult<CantorState> {
    let b: PatchCantor = parse_body(&body)?;
    if b.commands.is_empty() || b.commands.len() > CANTOR_MAX_COMMANDS {
        return Err(Error(ApiError::invalid(
            "commands",
            format!("1 to {CANTOR_MAX_COMMANDS} commands"),
        )));
    }
    let mut role = SiteRole::Operator;
    for c in &b.commands {
        let needed = crate::cantor::commands::needed(&c.cmd, &c.body).map_err(Error)?;
        if needed == SiteRole::Admin {
            role = SiteRole::Admin;
        }
    }
    let admin = role == SiteRole::Admin;
    let (action, detail) = if admin {
        (
            "cantor.setup",
            json!({"commands": b.commands.iter().map(|c| json!({"cmd": c.cmd, "body": c.body})).collect::<Vec<_>>()}),
        )
    } else {
        (
            "cantor.mix",
            json!({"commands": b.commands.iter().map(|c| c.cmd.clone()).collect::<Vec<_>>()}),
        )
    };
    let r = run(
        &app,
        &access,
        peer,
        role,
        action,
        detail,
        admin,
        move |c, _| c.run(&b.commands),
    )
    .await?;
    ok(r)
}

async fn plugins(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    RawQuery(q): RawQuery,
) -> ApiResult<Value> {
    let rescan = matches!(query_param(q.as_deref(), "rescan"), Some("1" | "true"));
    if rescan {
        let r = run(
            &app,
            &access,
            peer,
            SiteRole::Admin,
            "cantor.plugins.rescan",
            json!({}),
            true,
            |c, _| c.plugins(true),
        )
        .await?;
        return ok(r);
    }
    let sh = app.shared.clone();
    let r = tokio::task::spawn_blocking(move || sh.cantor.plugins(false))
        .await
        .map_err(|e| err(ErrorCode::Internal, e.to_string()))?;
    ok(r.map_err(Error)?)
}

async fn plugin_params(State(app): State<AppState>, RawQuery(q): RawQuery) -> ApiResult<Value> {
    let q = q.as_deref();
    let num = |name: &str| -> Result<Option<u64>, Error> {
        match query_param(q, name) {
            None => Ok(None),
            Some(s) => s
                .parse::<u64>()
                .map(Some)
                .map_err(|_| Error(ApiError::invalid(name, format!("{name} is a number")))),
        }
    };
    let index =
        num("index")?.ok_or_else(|| Error(ApiError::invalid("index", "the plugin's index")))?;
    let which = match (num("channel")?, query_param(q, "bus"), num("fx")?) {
        (Some(n), None, None) => json!({"channel": n, "index": index}),
        (None, Some(b), None) => {
            let bus = b
                .parse::<u64>()
                .map(Value::from)
                .unwrap_or_else(|_| json!(b));
            json!({"bus": bus, "index": index})
        }
        (None, None, Some(k)) => json!({"fx": k, "index": index}),
        _ => {
            return Err(Error(ApiError::invalid(
                "channel",
                "a channel, a bus or an FX bus (one of them)",
            )));
        }
    };
    let sh = app.shared.clone();
    let r = tokio::task::spawn_blocking(move || sh.cantor.plugin_params(&which))
        .await
        .map_err(|e| err(ErrorCode::Internal, e.to_string()))?;
    ok(r.map_err(Error)?)
}

/// The Codex's media library server, while this box hosts the Codex and it is open.
fn library_server(sh: &Shared) -> Option<Arc<idn_library::server::LibraryServer>> {
    if sh.codex_is_host() {
        sh.library.server()
    } else {
        None
    }
}

async fn recordings(State(app): State<AppState>) -> ApiResult<protocol::CantorRecordings> {
    let sh = app.shared.clone();
    let r = tokio::task::spawn_blocking(move || {
        let lib = library_server(&sh);
        sh.cantor.recordings(lib.as_deref())
    })
    .await
    .map_err(|e| err(ErrorCode::Internal, e.to_string()))?;
    ok(r)
}

async fn peaks(
    State(app): State<AppState>,
    axum::extract::Query(q): axum::extract::Query<std::collections::HashMap<String, String>>,
) -> ApiResult<protocol::CantorPeaks> {
    let name = q
        .get("recording")
        .filter(|s| !s.is_empty())
        .cloned()
        .ok_or_else(|| Error(ApiError::invalid("recording", "the recording's name")))?;
    let num = |key: &str| -> Result<Option<u32>, Error> {
        q.get(key)
            .map(|s| {
                s.parse::<u32>()
                    .map_err(|_| Error(ApiError::invalid(key, format!("{key} is a number"))))
            })
            .transpose()
    };
    let track = num("track")?
        .map(|t| u16::try_from(t).map_err(|_| Error(ApiError::invalid("track", "a channel"))))
        .transpose()?;
    let points = num("points")?.unwrap_or(1000);
    let sh = app.shared.clone();
    let r = tokio::task::spawn_blocking(move || sh.cantor.peaks(&name, track, points))
        .await
        .map_err(|e| err(ErrorCode::Internal, e.to_string()))?;
    ok(r.map_err(Error)?)
}

async fn recording_rename(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    Path(name): Path<String>,
    body: Bytes,
) -> ApiResult<protocol::CantorRecordings> {
    let b: protocol::PatchCantorRecording = parse_body(&body)?;
    let r = run(
        &app,
        &access,
        peer,
        SiteRole::Operator,
        "cantor.recording.rename",
        json!({"recording": name, "title": b.title}),
        true,
        move |c, sh| c.rename_recording(library_server(sh).as_deref(), &name, &b.title),
    )
    .await?;
    ok(r)
}

async fn recording_delete(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    Path(name): Path<String>,
) -> ApiResult<protocol::CantorRecordings> {
    let by = app.shared.site.actor(&access, peer.ip()).client;
    let r = run(
        &app,
        &access,
        peer,
        SiteRole::Operator,
        "cantor.recording.delete",
        json!({"recording": name}),
        true,
        move |c, sh| c.delete_recording(library_server(sh).as_deref(), &name, &by),
    )
    .await?;
    ok(r)
}

/// Who placed a marker: the signed-in user, else the PC.
fn marker_by(app: &AppState, access: &Access, peer: SocketAddr) -> String {
    let a = app.shared.site.actor(access, peer.ip());
    a.user.unwrap_or(a.client)
}

async fn marker_now(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    body: Bytes,
) -> ApiResult<protocol::CantorMarker> {
    let b: protocol::PostCantorMarker = parse_body(&body)?;
    let by = marker_by(&app, &access, peer);
    let r = run(
        &app,
        &access,
        peer,
        SiteRole::Operator,
        "cantor.marker",
        json!({}),
        false,
        move |c, _| c.marker_now(&b, &by),
    )
    .await?;
    ok(r)
}

async fn marker_add(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    Path(name): Path<String>,
    body: Bytes,
) -> ApiResult<protocol::CantorRecordings> {
    let b: protocol::CantorMarkerChange = parse_body(&body)?;
    let by = marker_by(&app, &access, peer);
    let r = run(
        &app,
        &access,
        peer,
        SiteRole::Operator,
        "cantor.marker.add",
        json!({"recording": name}),
        false,
        move |c, sh| c.marker_add(library_server(sh).as_deref(), &name, &b, &by),
    )
    .await?;
    ok(r)
}

async fn marker_change(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    Path((name, id)): Path<(String, u32)>,
    body: Bytes,
) -> ApiResult<protocol::CantorRecordings> {
    let b: protocol::CantorMarkerChange = parse_body(&body)?;
    let r = run(
        &app,
        &access,
        peer,
        SiteRole::Operator,
        "cantor.marker.change",
        json!({"recording": name, "marker": id}),
        false,
        move |c, sh| c.marker_change(library_server(sh).as_deref(), &name, id, &b),
    )
    .await?;
    ok(r)
}

async fn marker_delete(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    Path((name, id)): Path<(String, u32)>,
) -> ApiResult<protocol::CantorRecordings> {
    let r = run(
        &app,
        &access,
        peer,
        SiteRole::Operator,
        "cantor.marker.delete",
        json!({"recording": name, "marker": id}),
        false,
        move |c, sh| c.marker_delete(library_server(sh).as_deref(), &name, id),
    )
    .await?;
    ok(r)
}

async fn tracks(State(app): State<AppState>) -> ApiResult<protocol::CantorTracks> {
    let sh = app.shared.clone();
    let r = tokio::task::spawn_blocking(move || sh.cantor.tracks())
        .await
        .map_err(|e| err(ErrorCode::Internal, e.to_string()))?;
    ok(r)
}

async fn track_put(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    Path(folder): Path<String>,
    body: Bytes,
) -> ApiResult<protocol::CantorTracks> {
    let b: protocol::PutCantorTrack = parse_body(&body)?;
    let r = run(
        &app,
        &access,
        peer,
        SiteRole::Operator,
        "cantor.track.describe",
        json!({"track": folder}),
        true,
        move |c, _| c.put_track(&folder, &b),
    )
    .await?;
    ok(r)
}

async fn track_delete(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    Path(folder): Path<String>,
) -> ApiResult<protocol::CantorTracks> {
    let r = run(
        &app,
        &access,
        peer,
        SiteRole::Operator,
        "cantor.track.delete",
        json!({"track": folder}),
        true,
        move |c, _| c.delete_track(&folder),
    )
    .await?;
    ok(r)
}

/// A stem uploaded: streamed into a hidden part file beside it, checked to be a WAV when whole,
/// then put in place (a stem that isn't one leaves the stem it would replace as it was).
async fn track_file(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    Path((folder, file)): Path<(String, String)>,
    body: axum::body::Body,
) -> ApiResult<protocol::CantorTracks> {
    use tokio::io::AsyncWriteExt;
    let detail = json!({"track": folder, "file": file});
    let actor = crate::codex::api::at_least(
        &app,
        &access,
        peer,
        SiteRole::Operator,
        "cantor.track.file",
        &detail,
    )
    .await?;
    let sh = app.shared.clone();
    let r: Result<protocol::CantorTracks, ApiError> = async {
        let (fo, fi) = (folder.clone(), file.clone());
        let path = tokio::task::spawn_blocking({
            let sh = sh.clone();
            move || sh.cantor.track_file_path(&fo, &fi)
        })
        .await
        .map_err(|e| ApiError::new(ErrorCode::Internal, e.to_string()))??;
        let part = path.with_file_name(format!(".{file}.part"));
        let io = |e: std::io::Error| {
            ApiError::new(
                ErrorCode::Internal,
                format!("the stem couldn't be written: {e}"),
            )
        };
        let mut out = tokio::fs::File::create(&part).await.map_err(io)?;
        let mut stream = body.into_data_stream();
        let mut n: u64 = 0;
        let written: Result<(), ApiError> = async {
            while let Some(chunk) = stream.next().await {
                let chunk = chunk.map_err(|e| {
                    ApiError::new(ErrorCode::BadRequest, format!("the upload broke off: {e}"))
                })?;
                n += chunk.len() as u64;
                if n > protocol::CANTOR_MAX_STEM_BYTES {
                    return Err(ApiError::invalid(
                        "file",
                        format!(
                            "a stem is at most {} GiB",
                            protocol::CANTOR_MAX_STEM_BYTES >> 30
                        ),
                    ));
                }
                out.write_all(&chunk).await.map_err(io)?;
            }
            out.flush().await.map_err(io)?;
            Ok(())
        }
        .await;
        drop(out);
        if let Err(e) = written {
            let _ = tokio::fs::remove_file(&part).await;
            return Err(e);
        }
        tokio::task::spawn_blocking(move || sh.cantor.track_file_put(&part, &path))
            .await
            .map_err(|e| ApiError::new(ErrorCode::Internal, e.to_string()))?
    }
    .await;
    crate::codex::api::audit(
        &app,
        &actor,
        "cantor.track.file",
        detail,
        r.as_ref().err().map(|e| e.message.clone()),
    )
    .await;
    ok(r.map_err(Error)?)
}

/// The meters socket: a binary frame about [`CANTOR_METERS_PER_SECOND`] times a second while
/// the desk runs; the client may send a `CantorMetersRequest` (text) to add a channel's
/// spectrum (RTA).
async fn meters(
    State(app): State<AppState>,
    axum::Extension(mut access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    ws: WebSocketUpgrade,
    req: Request,
) -> Response {
    if let Access::Paired(c) = &mut access
        && c.session.is_none()
    {
        c.session = super::transept_video::query_session(req.uri().query());
    }
    if let Err(e) = crate::codex::api::at_least(
        &app,
        &access,
        peer,
        SiteRole::Operator,
        "cantor.meters",
        &json!({}),
    )
    .await
    {
        return e.into_response();
    }
    let token = ws::paired_token(&access, &req);
    ws.on_upgrade(move |socket| meters_connection(app, socket, access, peer, token))
}

async fn meters_connection(
    app: AppState,
    socket: WebSocket,
    access: Access,
    peer: SocketAddr,
    token: Option<String>,
) {
    let (mut sink, mut stream) = socket.split();
    let mut shutdown = app.shutdown.clone();
    let mut tick = tokio::time::interval(Duration::from_millis(
        1000 / u64::from(CANTOR_METERS_PER_SECOND.max(1)),
    ));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut recheck = tokio::time::interval(ws::RECHECK);
    recheck.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut alive = tokio::time::interval(app.ws_ping);
    alive.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut last_heard = Instant::now();
    let recheck_on = token.is_some() || matches!(access, Access::Paired(_));
    let mut rta: Option<u16> = None;
    let mut sequence = 0u64;
    if *shutdown.borrow() {
        return;
    }
    loop {
        tokio::select! {
            _ = tick.tick() => {
                let sh = app.shared.clone();
                let seq = sequence;
                let frame = tokio::task::spawn_blocking(move || sh.cantor.meters_frame(seq, rta))
                    .await
                    .ok()
                    .flatten();
                sequence += 1;
                if let Some(f) = frame
                    && sink.send(Message::Binary(f.into())).await.is_err()
                {
                    break;
                }
            }
            m = stream.next() => match m {
                Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                Some(Ok(Message::Text(t))) => {
                    last_heard = Instant::now();
                    match serde_json::from_str::<CantorMetersRequest>(t.as_str()) {
                        Ok(r) => rta = r.rta.filter(|n| *n >= 1),
                        Err(e) => tracing::debug!("Cantor meters: a request not understood: {e}"),
                    }
                }
                Some(Ok(_)) => last_heard = Instant::now(),
            },
            r = shutdown.changed() => {
                if r.is_err() || *shutdown.borrow() {
                    break;
                }
            }
            _ = alive.tick() => {
                if last_heard.elapsed() >= app.ws_ping * 3 {
                    tracing::info!("Cantor meters client stopped answering: dropped");
                    break;
                }
                if sink.send(Message::Ping(Default::default())).await.is_err() {
                    break;
                }
            }
            _ = recheck.tick(), if recheck_on => {
                if !super::transept_video::still_allowed(&app, &access, peer, token.as_deref()).await {
                    tracing::info!(
                        "a key was revoked or the operator role lost: its Cantor meters socket closes"
                    );
                    let _ = sink
                        .send(Message::Close(Some(CloseFrame {
                            code: ws::CLOSE_UNAUTHORIZED,
                            reason: Utf8Bytes::from_static("no longer allowed"),
                        })))
                        .await;
                    break;
                }
            }
        }
    }
}

/// Signs a socket in as the meters socket does (a site session as `?session=` too): an
/// operator, audited as `action` when refused. The key to check again while connected.
async fn sign_in_socket(
    app: &AppState,
    access: &mut Access,
    peer: SocketAddr,
    query: Option<String>,
    token: Option<String>,
    action: &str,
) -> Result<Option<String>, Error> {
    if let Access::Paired(c) = access
        && c.session.is_none()
    {
        c.session = super::transept_video::query_session(query.as_deref());
    }
    crate::codex::api::at_least(app, access, peer, SiteRole::Operator, action, &json!({})).await?;
    Ok(token)
}

/// What a socket's loop does besides its own work: the shutdown, pings, the role checked
/// again.
struct Keep {
    shutdown: tokio::sync::watch::Receiver<bool>,
    recheck: tokio::time::Interval,
    alive: tokio::time::Interval,
    last_heard: Instant,
    recheck_on: bool,
}

impl Keep {
    fn new(app: &AppState, access: &Access, token: &Option<String>) -> Keep {
        let mut recheck = tokio::time::interval(ws::RECHECK);
        recheck.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let mut alive = tokio::time::interval(app.ws_ping);
        alive.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        Keep {
            shutdown: app.shutdown.clone(),
            recheck,
            alive,
            last_heard: Instant::now(),
            recheck_on: token.is_some() || matches!(access, Access::Paired(_)),
        }
    }
}

/// `GET /cantor/headphones`: the desk's headphone bus for the engineer's PC (operators;
/// audited as `cantor.headphones` when refused). The server sends a 10 ms chunk per message
/// while the desk runs; the client sends nothing but pings. A client more than 0.64 s behind
/// (a big transfer sharing the site's link) loses the oldest chunks (the header's `sequence`
/// jumps). A key revoked or the role lost closes it (`4003`). With `?format=idn` it sends no
/// sound but where the bus is as IDN media ([`headphones_idn_connection`]).
async fn headphones(
    State(app): State<AppState>,
    axum::Extension(mut access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    ws: WebSocketUpgrade,
    req: Request,
) -> Response {
    let (q, t) = (
        req.uri().query().map(str::to_owned),
        ws::paired_token(&access, &req),
    );
    let idn = wants_idn(q.as_deref());
    let token = match sign_in_socket(&app, &mut access, peer, q, t, "cantor.headphones").await {
        Ok(t) => t,
        Err(e) => return e.into_response(),
    };
    if idn {
        return ws
            .on_upgrade(move |socket| headphones_idn_connection(app, socket, access, peer, token));
    }
    ws.on_upgrade(move |socket| headphones_connection(app, socket, access, peer, token))
}

/// The headphones socket's query asks for IDN media (`format=idn`).
fn wants_idn(query: Option<&str>) -> bool {
    query
        .unwrap_or("")
        .split('&')
        .any(|kv| kv.eq_ignore_ascii_case("format=idn"))
}

/// How often a headphones socket opened as IDN media looks whether the bus moved or a solo
/// came or went.
const IDN_LOOK_EVERY: Duration = Duration::from_millis(250);

/// The headphones socket opened as IDN media (`format=idn`): no chunks; the desk's IDN source
/// and the bus's two channels at once and again whenever that changes, as text
/// ([`protocol::CantorHeadphonesMessage`], from [`crate::cantor::Cantor::headphones_idn`]).
/// Counted while open ([`crate::cantor::monitor::IdnListen`]); pings, the role checked again
/// and the shutdown as the chunks' socket.
async fn headphones_idn_connection(
    app: AppState,
    socket: WebSocket,
    access: Access,
    peer: SocketAddr,
    token: Option<String>,
) {
    let cantor = app.shared.cantor.clone();
    let _listen = cantor.listen_idn();
    let (mut sink, mut stream) = socket.split();
    let mut k = Keep::new(&app, &access, &token);
    if *k.shutdown.borrow() {
        return;
    }
    let mut look = tokio::time::interval(IDN_LOOK_EVERY);
    look.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut sent: Option<protocol::CantorHeadphonesMessage> = None;
    loop {
        tokio::select! {
            _ = look.tick() => {
                let now = cantor.headphones_idn();
                if sent.as_ref() != Some(&now) {
                    let text = serde_json::to_string(&now).unwrap_or_default();
                    if sink.send(Message::Text(text.into())).await.is_err() {
                        break;
                    }
                    sent = Some(now);
                }
            }
            m = stream.next() => match m {
                Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                Some(Ok(_)) => k.last_heard = Instant::now(),
            },
            r = k.shutdown.changed() => {
                if r.is_err() || *k.shutdown.borrow() {
                    break;
                }
            }
            _ = k.alive.tick() => {
                if k.last_heard.elapsed() >= app.ws_ping * 3 {
                    tracing::info!("Cantor headphones (IDN) client stopped answering: dropped");
                    break;
                }
                if sink.send(Message::Ping(Default::default())).await.is_err() {
                    break;
                }
            }
            _ = k.recheck.tick(), if k.recheck_on => {
                if !super::transept_video::still_allowed(&app, &access, peer, token.as_deref()).await {
                    tracing::info!("the operator role lost: its Cantor headphones (IDN) socket closes");
                    let _ = sink.send(Message::Close(Some(CloseFrame {
                        code: ws::CLOSE_UNAUTHORIZED,
                        reason: Utf8Bytes::from_static("no longer allowed"),
                    }))).await;
                    break;
                }
            }
        }
    }
}

async fn headphones_connection(
    app: AppState,
    socket: WebSocket,
    access: Access,
    peer: SocketAddr,
    token: Option<String>,
) {
    use tokio::sync::broadcast::error::RecvError;
    let mut chunks = app.shared.cantor.headphones();
    let (mut sink, mut stream) = socket.split();
    let mut k = Keep::new(&app, &access, &token);
    if *k.shutdown.borrow() {
        return;
    }
    loop {
        tokio::select! {
            c = chunks.recv() => match c {
                Ok(c) => {
                    if sink.send(Message::Binary(c.as_slice().to_vec().into())).await.is_err() {
                        break;
                    }
                }
                // Fell more than the queue (`QUEUE_MS`) behind: the oldest are gone, it goes
                // on with the newest kept (the header's `sequence` jumps).
                Err(RecvError::Lagged(n)) => {
                    tracing::debug!(
                        "Cantor headphones socket over {} ms behind: {n} chunks lost",
                        crate::cantor::monitor::QUEUE_MS
                    );
                    continue;
                }
                Err(RecvError::Closed) => break,
            },
            m = stream.next() => match m {
                Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                Some(Ok(_)) => k.last_heard = Instant::now(),
            },
            r = k.shutdown.changed() => {
                if r.is_err() || *k.shutdown.borrow() {
                    break;
                }
            }
            _ = k.alive.tick() => {
                if k.last_heard.elapsed() >= app.ws_ping * 3 {
                    tracing::info!("Cantor headphones client stopped answering: dropped");
                    break;
                }
                if sink.send(Message::Ping(Default::default())).await.is_err() {
                    break;
                }
            }
            _ = k.recheck.tick(), if k.recheck_on => {
                if !super::transept_video::still_allowed(&app, &access, peer, token.as_deref()).await {
                    tracing::info!("the operator role lost: its Cantor headphones socket closes");
                    let _ = sink.send(Message::Close(Some(CloseFrame {
                        code: ws::CLOSE_UNAUTHORIZED,
                        reason: Utf8Bytes::from_static("no longer allowed"),
                    }))).await;
                    break;
                }
            }
        }
    }
}

/// `GET /cantor/talkback`: the engineer's talkback microphone from the PC (operators;
/// audited as `cantor.talkback` when refused). One PC at a time: `409` while another one is
/// connected or Cantor is off. Each binary message is a chunk (a `TranseptMonitorHeader` with
/// 1 or 2 channels at 48 kHz, then 16-bit PCM) fed on the talkback input; a chunk that isn't
/// one closes the socket (`1003`). Whether it is heard, and where, is the `talk` command's,
/// which the PC sends here as text (the command's body): run in the socket's order (a quick
/// tap's on and off never pass each other), each answered with a [`CantorTalkReply`]. The
/// socket gone, talk is turned off ([`crate::cantor::Talker`]).
async fn talkback(
    State(app): State<AppState>,
    axum::Extension(mut access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    ws: WebSocketUpgrade,
    req: Request,
) -> Response {
    let (q, t) = (
        req.uri().query().map(str::to_owned),
        ws::paired_token(&access, &req),
    );
    let token = match sign_in_socket(&app, &mut access, peer, q, t, "cantor.talkback").await {
        Ok(t) => t,
        Err(e) => return e.into_response(),
    };
    let talker = match app.shared.cantor.claim_talker() {
        Ok(t) => t,
        Err(e) => return Error(e).into_response(),
    };
    ws.max_message_size(protocol::CANTOR_TALKBACK_MAX_CHUNK)
        .on_upgrade(move |socket| talkback_connection(app, socket, access, peer, token, talker))
}

async fn talkback_connection(
    app: AppState,
    socket: WebSocket,
    access: Access,
    peer: SocketAddr,
    token: Option<String>,
    talker: crate::cantor::Talker,
) {
    let (mut sink, mut stream) = socket.split();
    let mut k = Keep::new(&app, &access, &token);
    if *k.shutdown.borrow() {
        return;
    }
    let cantor = app.shared.cantor.clone();
    let talker = Arc::new(talker);
    loop {
        tokio::select! {
            m = stream.next() => match m {
                Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                Some(Ok(Message::Binary(b))) => {
                    k.last_heard = Instant::now();
                    if let Err(e) = cantor.talk_chunk(&talker, &b) {
                        tracing::info!("Cantor talkback: {e}: the socket closes");
                        let _ = sink.send(Message::Close(Some(CloseFrame {
                            code: 1003,
                            reason: Utf8Bytes::from(e),
                        }))).await;
                        break;
                    }
                }
                Some(Ok(Message::Text(t))) => {
                    k.last_heard = Instant::now();
                    let reply = talk_message(&cantor, &talker, t.as_str()).await;
                    let text = serde_json::to_string(&reply).unwrap_or_else(|_| "{}".into());
                    if sink.send(Message::Text(text.into())).await.is_err() {
                        break;
                    }
                }
                Some(Ok(_)) => k.last_heard = Instant::now(),
            },
            r = k.shutdown.changed() => {
                if r.is_err() || *k.shutdown.borrow() {
                    break;
                }
            }
            _ = k.alive.tick() => {
                if k.last_heard.elapsed() >= app.ws_ping * 3 {
                    tracing::info!("Cantor talkback client stopped answering: dropped");
                    break;
                }
                if sink.send(Message::Ping(Default::default())).await.is_err() {
                    break;
                }
            }
            _ = k.recheck.tick(), if k.recheck_on => {
                if !super::transept_video::still_allowed(&app, &access, peer, token.as_deref()).await {
                    tracing::info!("the operator role lost: its Cantor talkback socket closes");
                    let _ = sink.send(Message::Close(Some(CloseFrame {
                        code: ws::CLOSE_UNAUTHORIZED,
                        reason: Utf8Bytes::from_static("no longer allowed"),
                    }))).await;
                    break;
                }
            }
        }
    }
    drop(talker);
}

/// Runs a `talk` text message from the talking PC (off the async threads, waited for, so the
/// socket's messages keep their order).
async fn talk_message(
    cantor: &Arc<crate::cantor::Cantor>,
    talker: &Arc<crate::cantor::Talker>,
    text: &str,
) -> CantorTalkReply {
    let body: Value = match serde_json::from_str(text) {
        Ok(v) => v,
        Err(e) => {
            return CantorTalkReply {
                error: Some(format!("talk: not JSON: {e}")),
            };
        }
    };
    let (c, t) = (cantor.clone(), talker.clone());
    let r = tokio::task::spawn_blocking(move || c.talk(&t, &body))
        .await
        .unwrap_or_else(|e| Err(ApiError::new(ErrorCode::Internal, e.to_string())));
    CantorTalkReply {
        error: r.err().map(|e| e.message),
    }
}

// ---- the musicians' phones (`crate::cantor::voice`) --------------------------------------------

async fn voice_state(State(app): State<AppState>) -> ApiResult<protocol::CantorVoice> {
    let sh = app.shared.clone();
    let st = tokio::task::spawn_blocking(move || sh.cantor.voice_state(&sh.site))
        .await
        .map_err(|e| err(ErrorCode::Internal, e.to_string()))?;
    ok(st)
}

/// The address the caller reached this server by (`Host`), for the pairing QR code.
fn server_address(req_headers: &axum::http::HeaderMap, app: &AppState) -> String {
    req_headers
        .get(axum::http::header::HOST)
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|h| !h.is_empty() && h.len() <= 255 && !h.contains(['/', '&', '?', '#', ' ']))
        .map(str::to_string)
        .unwrap_or_else(|| {
            app.shared
                .listening
                .get()
                .map_or_else(String::new, |a| a.to_string())
        })
}

async fn surfaces(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
) -> ApiResult<protocol::CantorSurfaces> {
    let r = run(
        &app,
        &access,
        peer,
        SiteRole::Admin,
        "cantor.surfaces.read",
        json!({}),
        false,
        |c, _| Ok(c.surfaces()),
    )
    .await?;
    ok(r)
}

async fn surfaces_put(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    body: Bytes,
) -> ApiResult<protocol::CantorSurfaces> {
    let b: protocol::PutCantorSurfaces = parse_body(&body)?;
    let detail = serde_json::to_value(&b).unwrap_or(Value::Null);
    let r = run(
        &app,
        &access,
        peer,
        SiteRole::Admin,
        "cantor.surfaces",
        detail,
        true,
        move |c, _| c.set_surfaces(&b),
    )
    .await?;
    ok(r)
}

async fn voice_setup(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    body: Bytes,
) -> ApiResult<protocol::CantorVoice> {
    let b: protocol::PutCantorVoiceSetup = parse_body(&body)?;
    let detail = serde_json::to_value(&b).unwrap_or(Value::Null);
    let r = run(
        &app,
        &access,
        peer,
        SiteRole::Admin,
        "cantor.voice.setup",
        detail,
        true,
        move |c, sh| c.voice_setup(&sh.site, &b),
    )
    .await?;
    ok(r)
}

async fn voice_sends(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    body: Bytes,
) -> ApiResult<protocol::CantorVoice> {
    let b: protocol::PutCantorVoiceSends = parse_body(&body)?;
    let detail = serde_json::to_value(&b).unwrap_or(Value::Null);
    let r = run(
        &app,
        &access,
        peer,
        SiteRole::Operator,
        "cantor.voice.sends",
        detail,
        true,
        move |c, sh| c.voice_sends(&sh.site, &b),
    )
    .await?;
    ok(r)
}

async fn voice_add(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    headers: axum::http::HeaderMap,
) -> ApiResult<protocol::CantorVoicePairing> {
    let server = server_address(&headers, &app);
    let r = run(
        &app,
        &access,
        peer,
        SiteRole::Operator,
        "cantor.voice.add",
        json!({}),
        true,
        move |c, _| c.voice_add(&server),
    )
    .await?;
    ok(r)
}

async fn voice_patch(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    Path(id): Path<String>,
    body: Bytes,
) -> ApiResult<protocol::CantorVoice> {
    let b: protocol::PatchCantorVoiceDevice = parse_body(&body)?;
    let mut detail = serde_json::to_value(&b).unwrap_or(Value::Null);
    detail["id"] = json!(id);
    let r = run(
        &app,
        &access,
        peer,
        SiteRole::Operator,
        "cantor.voice.device",
        detail,
        true,
        move |c, sh| c.voice_patch(&sh.site, &id, &b),
    )
    .await?;
    ok(r)
}

async fn voice_remove(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    Path(id): Path<String>,
) -> ApiResult<protocol::CantorVoice> {
    let r = run(
        &app,
        &access,
        peer,
        SiteRole::Operator,
        "cantor.voice.remove",
        json!({"id": id}),
        true,
        move |c, sh| c.voice_remove(&sh.site, &id),
    )
    .await?;
    ok(r)
}

async fn voice_remove_all(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
) -> ApiResult<protocol::CantorVoice> {
    let r = run(
        &app,
        &access,
        peer,
        SiteRole::Operator,
        "cantor.voice.removeAll",
        json!({}),
        true,
        move |c, sh| c.voice_remove_all(&sh.site),
    )
    .await?;
    ok(r)
}

async fn voice_archive(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    Path(id): Path<String>,
) -> ApiResult<protocol::CantorVoice> {
    let r = run(
        &app,
        &access,
        peer,
        SiteRole::Operator,
        "cantor.voice.archive",
        json!({"id": id}),
        true,
        move |c, sh| c.voice_archive(&sh.site, &id),
    )
    .await?;
    ok(r)
}

async fn voice_reactivate(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    Path(id): Path<String>,
) -> ApiResult<protocol::CantorVoice> {
    let r = run(
        &app,
        &access,
        peer,
        SiteRole::Operator,
        "cantor.voice.reactivate",
        json!({"id": id}),
        true,
        move |c, sh| c.voice_reactivate(&sh.site, &id),
    )
    .await?;
    ok(r)
}

async fn voice_new_code(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    Path(id): Path<String>,
    headers: axum::http::HeaderMap,
) -> ApiResult<protocol::CantorVoicePairing> {
    let server = server_address(&headers, &app);
    let r = run(
        &app,
        &access,
        peer,
        SiteRole::Operator,
        "cantor.voice.code",
        json!({"id": id}),
        true,
        move |c, _| c.voice_new_code(&id, &server),
    )
    .await?;
    ok(r)
}

/// The phone's enrolment: no key (the pairing code is the proof); wrong codes counted per
/// address.
async fn voice_enrol(
    State(app): State<AppState>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    body: Bytes,
) -> ApiResult<protocol::CantorVoiceEnrolled> {
    let b: protocol::CantorVoiceEnrol = parse_body(&body)?;
    let sh = app.shared.clone();
    let r = tokio::task::spawn_blocking(move || sh.cantor.voice_enrol(&sh.site, peer.ip(), &b))
        .await
        .map_err(|e| err(ErrorCode::Internal, e.to_string()))?;
    ok(r.map_err(Error)?)
}

/// The phone's tokens, for its credential (`Authorization: Bearer vcv1.…`).
async fn voice_session(
    State(app): State<AppState>,
    headers: axum::http::HeaderMap,
) -> ApiResult<protocol::CantorVoiceSession> {
    let server = server_address(&headers, &app);
    let credential = headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .map(str::trim)
        .unwrap_or("")
        .to_string();
    let sh = app.shared.clone();
    let r = tokio::task::spawn_blocking(move || {
        sh.cantor.voice_session(&sh.site, &credential, &server)
    })
    .await
    .map_err(|e| err(ErrorCode::Internal, e.to_string()))?;
    ok(r.map_err(Error)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_headphones_socket_takes_format_idn_from_its_query() {
        assert!(wants_idn(Some("format=idn")));
        assert!(wants_idn(Some("session=abc&format=idn")));
        assert!(wants_idn(Some("format=IDN&token=x")));
        assert!(!wants_idn(Some("session=abc")));
        assert!(!wants_idn(Some("format=pcm")));
        assert!(!wants_idn(Some("xformat=idn")));
        assert!(!wants_idn(None));
    }
}
