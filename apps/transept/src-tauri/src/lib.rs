//! Desktop shell of Vesper Transept, the livestream switcher's control app. The UI is the web
//! frontend in `../src`; this shell only adds what a browser can't do: finding Vesper servers on
//! the LAN over mDNS (the connect screen's list), and asking this machine's Vesper Launcher for
//! the PC's Transept key (`launcher`), which the Launcher's local API gives programs on the
//! machine, not web pages; and Settings ▸ Controllers' Stream Decks and MIDI controllers
//! (`controllers`); and receiving Program, Preview and the multiview as IDN media through this
//! PC's IDN Node for the webview (`media`). A second start brings the running Transept to the
//! front (single instance).

mod controllers;
mod launcher;
mod media;

use std::time::Duration;

use serde::Serialize;
use tauri::Manager;

/// Brings the main window to the front (a second start).
fn to_front(app: &tauri::AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
    }
}

/// A server found by mDNS, as the frontend's `discoverServers()` (`@vesper/client`) expects it.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Discovered {
    id: String,
    name: String,
    /// The name of the site the server runs (`None`: it runs none of its own).
    site: Option<String>,
    version: String,
    protocol_version: u32,
    /// `http://<address>:<port>`, or `None` when the record carried no address.
    base_url: Option<String>,
}

/// Browses `_vesper._tcp` for `timeout_ms` (default 1.5 s) and returns what answered.
#[tauri::command]
async fn discover_servers(timeout_ms: Option<u64>) -> Result<Vec<Discovered>, String> {
    let timeout = Duration::from_millis(timeout_ms.unwrap_or(1500).clamp(200, 10_000));
    let found = tauri::async_runtime::spawn_blocking(move || protocol::discover::discover(timeout))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())?;
    Ok(found
        .into_iter()
        .map(|s| {
            let base_url = s.base_url();
            Discovered {
                id: s.id,
                name: s.name,
                site: s.site,
                version: s.version,
                protocol_version: s.protocol_version,
                base_url,
            }
        })
        .collect())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            to_front(app);
        }))
        // Settings ▸ Controllers' Export… (its save dialog, used from Rust).
        .plugin(tauri_plugin_dialog::init())
        .manage(controllers::Controllers::default())
        .manage(media::Media::default())
        .invoke_handler(tauri::generate_handler![
            discover_servers,
            launcher::launcher_app_key,
            launcher::launcher_app_key_reissue,
            launcher::launcher_link,
            controllers::controllers_list,
            controllers::streamdeck_set_keys,
            controllers::streamdeck_brightness,
            controllers::midi_send,
            controllers::midi_listen,
            controllers::controllers_save,
            media::media_node,
            media::media_open,
            media::media_ready,
            media::media_close
        ])
        .run(tauri::generate_context!())
        .expect("error while running Vesper Transept");
}
