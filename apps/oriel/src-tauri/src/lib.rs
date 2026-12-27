//! Desktop shell of the control app. The UI is the web frontend in `../src`; this shell only
//! adds what a browser can't do: finding servers on the LAN over mDNS, and the SongSelect
//! Downloads watcher's look at the user's Downloads folder (listing it, and reading a file to
//! tell whether it is a SongSelect song, by its content). It also takes `vesper-oriel://` links
//! (`vesper-oriel://library` opens the Library, `vesper-oriel://open` only brings Oriel to the
//! front): the installers register the scheme (`plugins.deep-link` in tauri.conf.json), the
//! system starts Oriel with the link as its argument, and a second start hands its arguments to
//! the running Oriel (single instance), which comes to the front and passes the link on to the
//! frontend (`src/lib/link.ts`). And it asks this machine's Vesper Launcher for the PC's Oriel
//! key (`launcher`), which the Launcher's local API gives programs on the machine, not web pages.
//! Import ▸ ProPresenter Library… reads the ProPresenter library on this computer and sends the
//! chosen part to a Codex as a Vesper package (`ppimport`). Settings ▸ Controllers: Stream
//! Decks (USB HID) and MIDI controllers, read and drawn here (`controllers`).

mod controllers;
mod launcher;
mod ppimport;

use std::path::Path;
use std::sync::Mutex;
use std::time::Duration;

use serde::Serialize;
use tauri::{Emitter, Manager};

/// The URL scheme of Oriel's links.
const LINK_SCHEME: &str = "vesper-oriel";

/// The frontend event that carries a link given to a second start.
const LINK_EVENT: &str = "oriel-link";

/// The first `vesper-oriel:` link among a start's arguments (the program's own path included).
fn link_in<S: AsRef<str>>(args: impl IntoIterator<Item = S>) -> Option<String> {
    args.into_iter().find_map(|a| {
        let a = a.as_ref().trim();
        let (scheme, _) = a.split_once(':')?;
        scheme
            .eq_ignore_ascii_case(LINK_SCHEME)
            .then(|| a.to_string())
    })
}

/// The link Oriel was started with, until the frontend takes it.
struct LaunchLink(Mutex<Option<String>>);

/// The link Oriel was started with (`vesper-oriel://site`), once; `None` afterwards or when it
/// was started without one.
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

/// A file in the Downloads folder, as the frontend's `listDownloads()` expects it.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DownloadFile {
    name: String,
    size: u64,
    /// Last written, ms since the Unix epoch.
    modified_ms: u64,
}

/// A download recognised as a SongSelect song (the frontend's `downloadedSong()`).
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DownloadedSong {
    name: String,
    title: Option<String>,
    data: Vec<u8>,
}

/// Most files listed (a Downloads folder can hold thousands; the newest are kept).
const MAX_LISTED: usize = 5000;

/// The regular files directly in `dir` (not folders, not links), newest first.
fn list_files(dir: &Path) -> Result<Vec<DownloadFile>, String> {
    let entries = std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut out: Vec<DownloadFile> = entries
        .flatten()
        .filter_map(|e| {
            // (`DirEntry::metadata` doesn't follow a link.)
            let m = e.metadata().ok().filter(|m| m.is_file())?;
            let name = e.file_name().into_string().ok()?;
            let modified_ms = m
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_millis() as u64);
            Some(DownloadFile {
                name,
                size: m.len(),
                modified_ms,
            })
        })
        .collect();
    out.sort_by_key(|f| std::cmp::Reverse(f.modified_ms));
    out.truncate(MAX_LISTED);
    Ok(out)
}

/// `name` in `dir` if it is a SongSelect song: a plain file name (no folders), a regular file
/// no larger than a song file can be, recognised by its content.
fn read_song(dir: &Path, name: &str) -> Result<Option<DownloadedSong>, String> {
    let plain = !name.is_empty()
        && Path::new(name).file_name().and_then(|n| n.to_str()) == Some(name)
        && name != "."
        && name != "..";
    if !plain {
        return Err("not a file name".into());
    }
    let path = dir.join(name);
    let Ok(m) = std::fs::symlink_metadata(&path) else {
        return Ok(None);
    };
    if !m.is_file() || m.len() > model::songselect::MAX_FILE_BYTES as u64 {
        return Ok(None);
    }
    let Ok(data) = std::fs::read(&path) else {
        return Ok(None);
    };
    Ok(model::songselect::recognise(&data).map(|r| DownloadedSong {
        name: name.to_string(),
        title: r.title,
        data,
    }))
}

fn downloads_dir(app: &tauri::AppHandle) -> Result<std::path::PathBuf, String> {
    app.path()
        .download_dir()
        .map_err(|e| format!("no Downloads folder: {e}"))
}

/// The files in the user's Downloads folder.
#[tauri::command]
async fn downloads_list(app: tauri::AppHandle) -> Result<Vec<DownloadFile>, String> {
    let dir = downloads_dir(&app)?;
    tauri::async_runtime::spawn_blocking(move || list_files(&dir))
        .await
        .map_err(|e| e.to_string())?
}

/// A file of the Downloads folder if it is a SongSelect song, else `None`.
#[tauri::command]
async fn downloads_song(
    app: tauri::AppHandle,
    name: String,
) -> Result<Option<DownloadedSong>, String> {
    let dir = downloads_dir(&app)?;
    tauri::async_runtime::spawn_blocking(move || read_song(&dir, &name))
        .await
        .map_err(|e| e.to_string())?
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        // First: a second start (a link, the Start menu while Oriel runs) hands its arguments
        // to this one and exits.
        .plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
            to_front(app);
            if let Some(link) = link_in(&args) {
                let _ = app.emit_to("main", LINK_EVENT, link);
            }
        }))
        // The `vesper-oriel` scheme, which the installers register (its configuration).
        .plugin(tauri_plugin_deep_link::init())
        // The folder picker and Save report… of Import ▸ ProPresenter Library… (used from Rust).
        .plugin(tauri_plugin_dialog::init())
        .manage(LaunchLink(Mutex::new(link_in(std::env::args()))))
        .manage(ppimport::PpImport::default())
        .manage(controllers::Controllers::default())
        .invoke_handler(tauri::generate_handler![
            discover_servers,
            downloads_list,
            downloads_song,
            launch_link,
            launcher::launcher_app_key,
            launcher::launcher_app_key_reissue,
            launcher::launcher_link,
            launcher::launcher_waiting,
            launcher::launcher_waiting_answer,
            ppimport::pp_default_folder,
            ppimport::pp_pick_folder,
            ppimport::pp_scan,
            ppimport::pp_server_documents,
            ppimport::pp_send,
            ppimport::pp_cancel,
            ppimport::pp_save_report,
            controllers::controllers_list,
            controllers::streamdeck_set_keys,
            controllers::streamdeck_brightness,
            controllers::midi_send,
            controllers::midi_listen,
            controllers::controllers_save
        ])
        .run(tauri::generate_context!())
        .expect("error while running the control app");
}

#[cfg(test)]
mod tests {
    use super::*;

    const SONG: &str = "Paper Boats\n\nVerse 1\nPaper boats upon the stream\n\nRiley Placeholder | Casey Invented\nCCLI Song # 7000001\n\u{a9} 2004 Imaginary Hymns\nFor use solely with the SongSelect Terms of Use. All rights reserved. www.ccli.com\nCCLI License # 1112223\n";

    #[test]
    fn a_downloaded_songselect_file_is_listed_and_recognised() {
        let dir = std::env::temp_dir().join(format!("oriel-downloads-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("a folder")).unwrap();
        std::fs::write(dir.join("download (3).txt"), SONG).unwrap();
        std::fs::write(dir.join("notes.txt"), "Milk\nBread\n").unwrap();
        let names: Vec<String> = list_files(&dir)
            .unwrap()
            .into_iter()
            .map(|f| f.name)
            .collect();
        assert!(
            names.contains(&"download (3).txt".to_string())
                && !names.contains(&"a folder".to_string())
        );
        let s = read_song(&dir, "download (3).txt").unwrap().unwrap();
        assert_eq!(s.title.as_deref(), Some("Paper Boats"));
        assert!(read_song(&dir, "notes.txt").unwrap().is_none());
        assert!(read_song(&dir, "missing.txt").unwrap().is_none());
        assert!(read_song(&dir, "../notes.txt").is_err());
        assert!(read_song(&dir, "a folder").unwrap().is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_link_is_found_among_the_start_arguments() {
        assert_eq!(
            link_in([
                "C:\\Program Files\\Vesper Oriel\\vesper-oriel.exe",
                "vesper-oriel://site"
            ]),
            Some("vesper-oriel://site".to_string())
        );
        assert_eq!(
            link_in(["/usr/bin/vesper-oriel", " VESPER-ORIEL://open/ "]),
            Some("VESPER-ORIEL://open/".to_string())
        );
        assert_eq!(link_in(["/usr/bin/vesper-oriel"]), None);
        assert_eq!(
            link_in(["/usr/bin/vesper-oriel", "--flag", "https://example.com"]),
            None
        );
        assert_eq!(
            link_in(["/usr/bin/vesper-oriel", "vesper-orielx://site"]),
            None
        );
    }
}
