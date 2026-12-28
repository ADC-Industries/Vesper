//! The server and its machine for Vesper Site Manager (README, "The server's machine (for Vesper
//! Site Manager)"):
//!
//! | Route | |
//! |---|---|
//! | `GET /outputs/status` | `OutputReport[]`: every output with its screen, transport, switched on or not, and while it runs its live status (as `GET /server/details`: any client) |
//! | `GET /server/machine` | `MachineDetails {gpu, network, volumes}` (admins) |
//! | `GET /server/log?maxBytes=` | `LogTail`: the end of the server's own log (admins; 256 KiB, at most 4 MiB) |
//! | `GET /server/log/download` | the whole kept log as a text file (admins) |
//!
//! The Launcher's log comes through the server machine's pass-through
//! (`GET /server-machine/log`, [`super::server_machine`]).

use super::*;
use crate::codex::api::admin;
use crate::log_tail;
use protocol::{ListenPort, MachineDetails, NetworkDetails, OutputReport, OutputState};
use serde_json::json;

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route("/outputs/status", get(outputs_status))
        .route("/server/machine", get(machine))
        .route("/server/log", get(log))
        .route("/server/log/download", get(log_download))
}

async fn outputs_status(State(app): State<AppState>) -> ApiResult<Vec<OutputReport>> {
    let snap = app.show.snapshot();
    let d = app.shared.data();
    ok(reports(&d.outputs, &d.screens, &snap.state.screens))
}

/// How a binding sends, in a word (see [`OutputReport::transport`]).
fn transport(t: &model::OutputTransport) -> &'static str {
    use model::OutputTransport as T;
    match t {
        T::Idn { .. } => "idn",
        T::Omt { .. } => "omt",
        T::Display {
            fullscreen: false, ..
        } => "window",
        T::Display { .. } => "display",
        T::Sdi { .. } => "sdi",
        T::Placeholder => "placeholder",
        T::Unknown => "unknown",
    }
}

/// Every binding in configuration order (with its live status when it runs), then the
/// command-line outputs of each running screen.
fn reports(
    bindings: &[model::OutputBinding],
    screens: &[model::Screen],
    running: &[protocol::ScreenState],
) -> Vec<OutputReport> {
    let screen_name = |id: model::ScreenId| {
        screens
            .iter()
            .find(|s| s.id == id)
            .map(|s| s.name.clone())
            .unwrap_or_default()
    };
    let screen_on = |id: model::ScreenId| running.iter().find(|s| s.id == id).map(|s| s.enabled);
    let live_of = |id: model::OutputId| -> Option<OutputState> {
        running
            .iter()
            .flat_map(|s| s.outputs.iter())
            .find(|o| o.binding == Some(id))
            .cloned()
    };
    let mut out: Vec<OutputReport> = bindings
        .iter()
        .map(|b| OutputReport {
            binding: Some(b.id),
            name: b.name.clone(),
            screen: b.screen,
            screen_name: screen_name(b.screen),
            screen_enabled: screen_on(b.screen).unwrap_or(false),
            transport: transport(&b.transport).into(),
            enabled: b.enabled,
            live: live_of(b.id),
        })
        .collect();
    for s in running {
        for o in s.outputs.iter().filter(|o| o.binding.is_none()) {
            out.push(OutputReport {
                binding: None,
                name: o.name.clone(),
                screen: s.id,
                screen_name: s.name.clone(),
                screen_enabled: s.enabled,
                transport: o.kind.clone(),
                enabled: true,
                live: Some(o.clone()),
            });
        }
    }
    out
}

async fn machine(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
) -> ApiResult<MachineDetails> {
    admin(&app, &access, peer, "server/machine", &json!({})).await?;
    let remote_compat = app.remote_compat.status().await;
    let sh = app.shared.clone();
    let d = tokio::task::spawn_blocking(move || {
        let adapter = sh.display.status().adapter.clone();
        let mdns = sh.mdns_on.load(std::sync::atomic::Ordering::Acquire);
        let mut ports = Vec::new();
        if let Some(a) = sh.listening.get() {
            ports.push(port(a.port(), "api", &a.ip().to_string()));
        }
        if let Some(h) = sh.site.handle() {
            ports.push(port(h.discovery_port(), "siteDiscovery", "0.0.0.0"));
            if let Some((p, _)) = h.api() {
                ports.push(port(p, "siteManager", "0.0.0.0"));
            }
        }
        if let Some(p) = remote_compat.listening_port {
            let ip = sh
                .listening
                .get()
                .map_or_else(|| "0.0.0.0".into(), |a| a.ip().to_string());
            ports.push(port(p, "remoteCompat", &ip));
        }
        if let Some(l) = launcher_port(&sh.launcher_api) {
            ports.push(l);
        }
        let data = sh.data().root.clone();
        let codex = vesper_codex::Layout::new(&data).codex();
        let folders = [
            ("data", data.clone()),
            ("codex", codex.clone()),
            ("mediaLibrary", codex.join(vesper_codex::library::DIR)),
            ("media", data.join("media")),
        ];
        MachineDetails {
            gpu: crate::machine::gpu(adapter.as_ref()),
            network: NetworkDetails {
                interfaces: crate::machine::interfaces(&crate::machine::addresses(), mdns),
                mdns,
                ports,
            },
            volumes: crate::machine::volumes(&folders),
        }
    })
    .await
    .map_err(|e| err(ErrorCode::Internal, e.to_string()))?;
    ok(d)
}

fn port(port: u16, what: &str, address: &str) -> ListenPort {
    ListenPort {
        port,
        what: what.into(),
        address: address.into(),
    }
}

/// The Launcher's local API's port, from its address (`http://127.0.0.1:5556`).
fn launcher_port(api: &str) -> Option<ListenPort> {
    let host = api.split("://").nth(1)?.split('/').next()?;
    let (ip, p) = host.rsplit_once(':')?;
    Some(port(p.parse().ok()?, "launcher", ip))
}

/// `maxBytes` of a query (`default` without one; at most [`log_tail::KEEP`]).
pub(super) fn max_bytes(query: Option<&str>, default: usize) -> Result<usize, Error> {
    match query_param(query, "maxBytes") {
        None => Ok(default),
        Some(v) => v
            .parse::<usize>()
            .map(|n| n.clamp(1, log_tail::KEEP))
            .map_err(|_| err(ErrorCode::BadRequest, "maxBytes: a number of bytes")),
    }
}

async fn log(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    uri: axum::http::Uri,
) -> ApiResult<protocol::LogTail> {
    admin(&app, &access, peer, "server/log", &json!({})).await?;
    let max = max_bytes(uri.query(), log_tail::DEFAULT_TAIL)?;
    ok(log_tail::global().tail(max))
}

async fn log_download(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
) -> Result<Response, Error> {
    admin(&app, &access, peer, "server/log", &json!({})).await?;
    let t = log_tail::global().tail(log_tail::KEEP);
    let name = format!(
        "vesper-{}.log",
        chrono::Local::now().format("%Y-%m-%d-%H%M%S")
    );
    Ok((
        [
            (
                axum::http::header::CONTENT_TYPE,
                "text/plain; charset=utf-8".to_string(),
            ),
            (
                axum::http::header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"{name}\""),
            ),
        ],
        t.text,
    )
        .into_response())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_launchers_port_from_its_address() {
        let p = launcher_port("http://127.0.0.1:5556").unwrap();
        assert_eq!((p.port, p.address.as_str()), (5556, "127.0.0.1"));
        assert!(launcher_port("nonsense").is_none());
    }
}
