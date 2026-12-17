//! Desktop shell of Cantor Live (Vesper Cantor), the live sound desk's control app. The UI is the web
//! frontend in `../src`; this shell only adds what a browser can't do: finding Vesper servers on
//! the LAN over mDNS (the connect screen's list), and asking this machine's Vesper Launcher for
//! the PC's Cantor key (`launcher`), which the Launcher's local API gives programs on the
//! machine, not web pages; and the engineer's headphones as IDN media (`phones`: the desk's
//! headphone bus received through the PC's IDN Node and played on the chosen output device).
//! A second start brings the running Cantor to the front (single instance).

mod launcher;
mod phones;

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
        .manage(phones::Phones::default())
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            to_front(app);
        }))
        .invoke_handler(tauri::generate_handler![
            discover_servers,
            launcher::launcher_app_key,
            launcher::launcher_app_key_reissue,
            launcher::launcher_link,
            phones::phones_node,
            phones::phones_outputs,
            phones::phones_open,
            phones::phones_volume,
            phones::phones_close
        ])
        .run(tauri::generate_context!())
        .expect("error while running Cantor Live");
}
