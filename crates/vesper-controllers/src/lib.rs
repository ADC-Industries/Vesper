//! Stream Decks and MIDI controllers driven by a Vesper desktop app itself (Oriel's and
//! Transept's Settings ▸ Controllers), over USB, without Elgato's software. Two threads start
//! with [`Controllers::start`]: one finds Stream Decks (plugged in and out) and runs each, one
//! listens to the MIDI inputs the app wants. Key presses and MIDI messages go to the app's
//! frontend as events (`streamdeck-key`, `midi-message`), the lists as `controllers-changed`,
//! through the `emit` function the app's shell gives (Tauri's `emit`); the frontend maps them to
//! its actions (`@vesper/client`'s `controllers`) and sends back what each key shows
//! ([`Controllers::set_keys`]) and pad lights ([`Controllers::midi_send`]).
//!
//! The shells' Tauri commands are thin wrappers around [`Controllers`].

pub mod keyimage;
pub mod midi;
pub mod streamdeck;

use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::thread;

use serde::Serialize;

pub use keyimage::KeyFace;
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

/// How the shell sends an event to its frontend: the event's name and its payload.
pub type Emit = dyn Fn(&str, serde_json::Value) + Send + Sync;

/// Where the device threads report: the snapshot, and the frontend's events.
#[derive(Clone)]
pub struct Sink {
    snapshot: Arc<Mutex<Snapshot>>,
    emit: Arc<Emit>,
    /// The name the app gives itself to the system's MIDI (`Vesper Oriel`, `Vesper Transept`).
    client: &'static str,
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

/// The controllers' state (one per app; the shell keeps it as Tauri-managed state).
pub struct Controllers {
    snapshot: Arc<Mutex<Snapshot>>,
    running: Mutex<Option<Running>>,
    client: &'static str,
}

impl Controllers {
    /// `client`: the name the app gives itself to the system's MIDI (`Vesper Oriel`).
    pub fn new(client: &'static str) -> Self {
        Self {
            snapshot: Arc::default(),
            running: Mutex::new(None),
            client,
        }
    }

    /// Starts the threads once (later calls do nothing); events go out through `emit`.
    pub fn start(&self, emit: impl Fn(&str, serde_json::Value) + Send + Sync + 'static) {
        let Ok(mut running) = self.running.lock() else {
            return;
        };
        if running.is_some() {
            return;
        }
        let sink = Sink {
            snapshot: self.snapshot.clone(),
            emit: Arc::new(emit),
            client: self.client,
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

    /// The connected Stream Decks and MIDI inputs now.
    pub fn snapshot(&self) -> Snapshot {
        self.snapshot.lock().map(|s| s.clone()).unwrap_or_default()
    }

    /// What a deck's keys show (only the keys listed; the ones that didn't change aren't
    /// redrawn).
    pub fn set_keys(&self, device: String, keys: Vec<KeyFace>) {
        self.with(|r| r.deck.send(DeckCmd::SetKeys(device, keys)));
    }

    /// A deck's brightness, 0–100 %.
    pub fn brightness(&self, device: String, percent: u8) {
        self.with(|r| r.deck.send(DeckCmd::Brightness(device, percent)));
    }

    /// The MIDI inputs to listen to (`None`: every input, while Settings ▸ Controllers is open
    /// or a mapping is for any input; else the inputs the mappings use).
    pub fn midi_listen(&self, ports: Option<Vec<String>>) {
        self.with(|r| r.midi.send(MidiCmd::Listen(ports)));
    }

    /// A channel message (note on/off, control change, program change) for the MIDI output
    /// named like an input: a controller's pad lights.
    pub fn midi_send(&self, port: String, bytes: Vec<u8>) -> Result<(), String> {
        if !midi::sendable(&bytes) {
            return Err("only note, control change and program change messages".into());
        }
        self.with(|r| r.midi.send(MidiCmd::Send(port, bytes)));
        Ok(())
    }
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
            client: "Vesper Test",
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

    #[test]
    fn commands_before_start_do_nothing_and_a_bad_midi_message_is_refused() {
        let c = Controllers::new("Vesper Test");
        assert!(c.snapshot().decks.is_empty());
        c.set_keys("0080-A1".into(), Vec::new());
        c.midi_listen(None);
        assert!(c.midi_send("Pads".into(), vec![0x90, 36, 127]).is_ok());
        assert!(c.midi_send("Pads".into(), vec![0xf0, 1, 2, 3]).is_err());
    }
}
