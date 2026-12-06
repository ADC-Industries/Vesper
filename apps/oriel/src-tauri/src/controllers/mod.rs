//! Settings ▸ Controllers: Stream Decks and MIDI controllers driven by Oriel itself, over USB,
//! without Elgato's software. Two threads start with the first `controllers_list`: one finds
//! Stream Decks (plugged in and out) and runs each, one listens to every MIDI input. Key presses
//! and MIDI messages go to the frontend as events (`streamdeck-key`, `midi-message`), the lists
//! as `controllers-changed`; the frontend maps them to Vesper actions (`src/lib/controllers/`)
//! and sends back what each key shows (`streamdeck_set_keys`) and pad lights (`midi_send`).

pub mod keyimage;
pub mod midi;
pub mod streamdeck;

use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::thread;

use serde::Serialize;
use tauri::Emitter;

use keyimage::KeyFace;
use midi::{MidiCmd, MidiMessage, MidiPortInfo};
use streamdeck::{DeckCmd, DeckInfo};

/// The connected controllers and what keeps them from working.
#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub decks: Vec<DeckInfo>,
    pub midi: Vec<MidiPortInfo>,
    /// Why Stream Decks can't be used (a deck that can't be opened: on Linux, the udev rule).
    pub deck_problem: Option<String>,
    pub midi_problem: Option<String>,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct KeyEvent<'a> {
    device: &'a str,
    key: u8,
    down: bool,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct MidiEvent<'a> {
    port: &'a str,
    message: MidiMessage,
}

type Emit = dyn Fn(&str, serde_json::Value) + Send + Sync;

/// Where the device threads report: the snapshot, and the frontend's events.
#[derive(Clone)]
pub struct Sink {
    snapshot: Arc<Mutex<Snapshot>>,
    emit: Arc<Emit>,
}

impl Sink {
    fn changed(&self, f: impl FnOnce(&mut Snapshot)) {
        let snap = {
            let Ok(mut s) = self.snapshot.lock() else {
                return;
            };
            f(&mut s);
            s.clone()
        };
        if let Ok(v) = serde_json::to_value(snap) {
            (self.emit)("controllers-changed", v);
        }
    }
    pub fn decks(&self, mut decks: Vec<DeckInfo>) {
        decks.sort_by(|a, b| a.model.cmp(b.model).then(a.serial.cmp(&b.serial)));
        self.changed(|s| s.decks = decks);
    }
    pub fn midi_ports(&self, ports: Vec<MidiPortInfo>) {
        self.changed(|s| s.midi = ports);
    }
    pub fn problem(&self, kind: &str, msg: String) {
        self.changed(|s| match kind {
            "midi" => s.midi_problem = Some(msg),
            _ => s.deck_problem = Some(msg),
        });
    }
    pub fn clear_problem(&self, kind: &str) {
        self.changed(|s| match kind {
            "midi" => s.midi_problem = None,
            _ => s.deck_problem = None,
        });
    }
    pub fn key(&self, device: &str, key: u8, down: bool) {
        if let Ok(v) = serde_json::to_value(KeyEvent { device, key, down }) {
            (self.emit)("streamdeck-key", v);
        }
    }
    pub fn midi(&self, port: &str, message: MidiMessage) {
        if let Ok(v) = serde_json::to_value(MidiEvent { port, message }) {
            (self.emit)("midi-message", v);
        }
    }
}

struct Running {
    deck: Sender<DeckCmd>,
    midi: Sender<MidiCmd>,
}

/// The controllers' state (Tauri-managed).
#[derive(Default)]
pub struct Controllers {
    snapshot: Arc<Mutex<Snapshot>>,
    running: Mutex<Option<Running>>,
}

impl Controllers {
    /// Starts the threads once.
    fn start(&self, app: &tauri::AppHandle) {
        let Ok(mut running) = self.running.lock() else {
            return;
        };
        if running.is_some() {
            return;
        }
        let app = app.clone();
        let sink = Sink {
            snapshot: self.snapshot.clone(),
            emit: Arc::new(move |event, payload| {
                let _ = app.emit(event, payload);
            }),
        };
        let (deck_tx, deck_rx) = mpsc::channel();
        let (midi_tx, midi_rx) = mpsc::channel();
        let (s1, s2, tx) = (sink.clone(), sink, deck_tx.clone());
        let _ = thread::Builder::new()
            .name("streamdecks".into())
            .spawn(move || streamdeck::run(deck_rx, tx, s1));
        let _ = thread::Builder::new()
            .name("midi".into())
            .spawn(move || midi::run(midi_rx, s2));
        *running = Some(Running {
            deck: deck_tx,
            midi: midi_tx,
        });
    }

    fn with<T>(&self, f: impl FnOnce(&Running) -> T) -> Option<T> {
        self.running.lock().ok()?.as_ref().map(f)
    }
}

/// The connected Stream Decks and MIDI inputs (starts looking for them the first time).
#[tauri::command]
pub fn controllers_list(app: tauri::AppHandle, state: tauri::State<'_, Controllers>) -> Snapshot {
    state.start(&app);
    state.snapshot.lock().map(|s| s.clone()).unwrap_or_default()
}

/// What a deck's keys show (only the keys listed; the ones that didn't change aren't redrawn).
#[tauri::command]
pub fn streamdeck_set_keys(
    state: tauri::State<'_, Controllers>,
    device: String,
    keys: Vec<KeyFace>,
) {
    state.with(|r| r.deck.send(DeckCmd::SetKeys(device, keys)));
}

/// A deck's brightness, 0–100 %.
#[tauri::command]
pub fn streamdeck_brightness(state: tauri::State<'_, Controllers>, device: String, percent: u8) {
    state.with(|r| r.deck.send(DeckCmd::Brightness(device, percent)));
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
    state.with(|r| r.midi.send(MidiCmd::Listen(ports)));
}

/// A channel message (note on/off, control change, program change) for the MIDI output named
/// like an input: a controller's pad lights.
#[tauri::command]
pub fn midi_send(
    state: tauri::State<'_, Controllers>,
    port: String,
    bytes: Vec<u8>,
) -> Result<(), String> {
    if midi::parse(&bytes).is_none() || bytes.len() > 3 {
        return Err("only note, control change and program change messages".into());
    }
    state.with(|r| r.midi.send(MidiCmd::Send(port, bytes)));
    Ok(())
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sink_keeps_the_lists_and_emits_events() {
        let seen: Arc<Mutex<Vec<(String, serde_json::Value)>>> = Arc::default();
        let s2 = seen.clone();
        let sink = Sink {
            snapshot: Arc::default(),
            emit: Arc::new(move |e, v| s2.lock().unwrap().push((e.to_string(), v))),
        };
        sink.midi_ports(vec![MidiPortInfo {
            name: "Pads".into(),
            feedback: true,
            listening: true,
        }]);
        sink.problem(
            "streamdeck",
            "Stream Deck Mini found but can't be opened".into(),
        );
        sink.key("0080-A1", 4, true);
        sink.midi(
            "Pads",
            MidiMessage::NoteOn {
                channel: 1,
                number: 36,
                value: 90,
            },
        );
        let seen = seen.lock().unwrap();
        assert_eq!(seen[0].0, "controllers-changed");
        assert_eq!(seen[0].1["midi"][0]["name"], "Pads");
        assert_eq!(
            seen[1].1["deckProblem"],
            "Stream Deck Mini found but can't be opened"
        );
        assert_eq!(
            seen[2].1,
            serde_json::json!({"device": "0080-A1", "key": 4, "down": true})
        );
        assert_eq!(seen[3].0, "midi-message");
        assert_eq!(seen[3].1["message"]["kind"], "noteOn");
        assert_eq!(seen[3].1["port"], "Pads");
    }
}
