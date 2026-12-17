//! Settings ▸ Controllers: Stream Decks and MIDI controllers driven by Transept itself, over
//! USB, without Elgato's software. The devices are run by the shared `vesper-controllers` crate
//! (also Oriel's); these are its Tauri commands. Its threads start with the first
//! `controllers_list`; key presses and MIDI messages go to the frontend as events
//! (`streamdeck-key`, `midi-message`), the lists as `controllers-changed`; the frontend maps them
//! to switcher actions (`src/lib/controllerActions.ts`) and sends back what each key shows
//! (`streamdeck_set_keys`) and pad lights (`midi_send`).

use tauri::Emitter;
use vesper_controllers::{KeyFace, Snapshot};

/// The controllers' state (Tauri-managed).
pub struct Controllers(vesper_controllers::Controllers);

impl Default for Controllers {
    fn default() -> Self {
        Self(vesper_controllers::Controllers::new("Vesper Transept"))
    }
}

impl Controllers {
    /// Starts the threads once.
    fn start(&self, app: &tauri::AppHandle) {
        let app = app.clone();
        self.0.start(move |event, payload| {
            let _ = app.emit(event, payload);
        });
    }
}

/// The connected Stream Decks and MIDI inputs (starts looking for them the first time).
#[tauri::command]
pub fn controllers_list(app: tauri::AppHandle, state: tauri::State<'_, Controllers>) -> Snapshot {
    state.start(&app);
    state.0.snapshot()
}

/// What a deck's keys show (only the keys listed; the ones that didn't change aren't redrawn).
#[tauri::command]
pub fn streamdeck_set_keys(
    state: tauri::State<'_, Controllers>,
    device: String,
    keys: Vec<KeyFace>,
) {
    state.0.set_keys(device, keys);
}

/// A deck's brightness, 0–100 %.
#[tauri::command]
pub fn streamdeck_brightness(state: tauri::State<'_, Controllers>, device: String, percent: u8) {
    state.0.brightness(device, percent);
}

/// The MIDI inputs to listen to (`None`: every input, while Settings ▸ Controllers is open or
/// a mapping is for any input; else the inputs the mappings use).
#[tauri::command]
pub fn midi_listen(
    app: tauri::AppHandle,
    state: tauri::State<'_, Controllers>,
    ports: Option<Vec<String>>,
) {
    state.start(&app);
    state.0.midi_listen(ports);
}

/// A channel message (note on/off, control change, program change) for the MIDI output named
/// like an input: a controller's pad lights.
#[tauri::command]
pub fn midi_send(
    state: tauri::State<'_, Controllers>,
    port: String,
    bytes: Vec<u8>,
) -> Result<(), String> {
    state.0.midi_send(port, bytes)
}

/// Export…: the save dialog, then the mappings written; the file's path, or `None` (closed).
#[tauri::command]
pub async fn controllers_save(
    app: tauri::AppHandle,
    text: String,
    name: String,
) -> Result<Option<String>, String> {
    use tauri_plugin_dialog::DialogExt;
    tauri::async_runtime::spawn_blocking(move || {
        let Some(p) = app
            .dialog()
            .file()
            .set_title("Export controller mappings")
            .set_file_name(&name)
            .add_filter("JSON", &["json"])
            .blocking_save_file()
            .and_then(|f| f.into_path().ok())
        else {
            return Ok(None);
        };
        std::fs::write(&p, text).map_err(|e| format!("{}: {e}", p.display()))?;
        Ok(Some(p.to_string_lossy().into_owned()))
    })
    .await
    .map_err(|e| e.to_string())?
}
