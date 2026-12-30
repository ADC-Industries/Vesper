//! Desktop shell of Vesper Site Manager. The UI is the web frontend in `../src`, the same one the
//! server serves at `/admin/`; this shell only adds what a browser can't do: finding Vesper
//! servers on the LAN over mDNS (the connect screen's list), asking this machine's Vesper
//! Launcher for the PC's Site Manager key (`launcher`), which the Launcher's local API gives
//! programs on the machine, not web pages, and taking `vesper-site-manager://` links
//! (`vesper-site-manager://open?server=…`): the installers register the scheme
//! (`plugins.deep-link` in tauri.conf.json), the system starts the app with the link as its
//! argument, and a second start hands its arguments to the running one (single instance), which
//! comes to the front and passes the link on to the frontend (`src/lib/link.ts`).

mod launcher;
mod login;

use std::sync::Mutex;
use std::time::Duration;

use serde::Serialize;
use tauri::{Emitter, Manager};

/// The URL scheme of the app's links.
const LINK_SCHEME: &str = "vesper-site-manager";

/// The frontend event that carries a link given to a second start.
const LINK_EVENT: &str = "site-manager-link";

/// The first `vesper-site-manager:` link among a start's arguments (the program's own path
/// included).
fn link_in<S: AsRef<str>>(args: impl IntoIterator<Item = S>) -> Option<String> {
    args.into_iter().find_map(|a| {
        let a = a.as_ref().trim();
        let (scheme, _) = a.split_once(':')?;
        scheme
            .eq_ignore_ascii_case(LINK_SCHEME)
            .then(|| a.to_string())
    })
}

/// The link the app was started with, until the frontend takes it.
struct LaunchLink(Mutex<Option<String>>);

/// The link the app was started with, once; `None` afterwards or when it was started without one.
#[tauri::command]
fn launch_link(state: tauri::State<'_, LaunchLink>) -> Option<String> {
    state.0.lock().ok()?.take()
}

/// Brings the main window to the front (a second start, a link).
fn to_front(app: &tauri::AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
    }
}

/// A server found by mDNS, as the frontend's `discoverServers()` expects it.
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
        // First: a second start (a link, the Start menu while the app runs) hands its arguments
        // to this one and exits.
        .plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
            to_front(app);
            if let Some(link) = link_in(&args) {
                let _ = app.emit_to("main", LINK_EVENT, link);
            }
        }))
        // The `vesper-site-manager` scheme, which the installers register (its configuration).
        .plugin(tauri_plugin_deep_link::init())
        .manage(LaunchLink(Mutex::new(link_in(std::env::args()))))
        .invoke_handler(tauri::generate_handler![
            discover_servers,
            launch_link,
            launcher::launcher_app_key,
            launcher::launcher_app_key_reissue,
            launcher::launcher_link,
            launcher::password_reset_server,
            launcher::password_reset,
            login::admin_login_answer
        ])
        .run(tauri::generate_context!())
        .expect("error while running Vesper Site Manager");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_is_found_among_the_start_arguments() {
        assert_eq!(
            link_in([
                "C:\\Program Files\\Vesper Site Manager\\vesper-site-manager.exe",
                "vesper-site-manager://open?server=127.0.0.1:5555"
            ]),
            Some("vesper-site-manager://open?server=127.0.0.1:5555".to_string())
        );
        assert_eq!(link_in(["/usr/bin/vesper-site-manager"]), None);
        assert_eq!(
            link_in(["/usr/bin/vesper-site-manager", "vesper-oriel://open"]),
            None
        );
    }
}
