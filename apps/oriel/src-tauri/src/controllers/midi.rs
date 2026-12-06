//! MIDI inputs (midir: ALSA on Linux, WinMM on Windows): the inputs are listed (plugged in and
//! out found by looking every two seconds) and the ones the frontend wants are listened to; their
//! note on and off, control change and program change go to the frontend. A note on sent back to the output of the same name lights a
//! controller's pad (feedback: velocity 127 for active, 0 for off).

use std::collections::HashMap;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

use midir::{MidiInput, MidiInputConnection, MidiOutput, MidiOutputConnection};
use serde::Serialize;

use super::Sink;

/// The name Oriel gives itself to the system's MIDI (its own ports are left out of the lists).
const CLIENT: &str = "Vesper Oriel";

/// A message from a controller.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum MidiMessage {
    /// A key or pad pressed (`value`: the velocity, 1–127).
    NoteOn { channel: u8, number: u8, value: u8 },
    /// Released (a note on with velocity 0 too).
    NoteOff { channel: u8, number: u8, value: u8 },
    /// A fader, knob or button sending control change (`value` 0–127).
    Cc { channel: u8, number: u8, value: u8 },
    /// A program change (`number`: the program, 0–127).
    Program { channel: u8, number: u8 },
}

/// One message (channels counted from 1); `None` for anything else (clock, SysEx, aftertouch…).
pub fn parse(bytes: &[u8]) -> Option<MidiMessage> {
    let status = *bytes.first()?;
    if !(0x80..0xf0).contains(&status) {
        return None;
    }
    let channel = (status & 0x0f) + 1;
    let d1 = bytes.get(1).copied().filter(|b| *b < 0x80);
    let d2 = bytes.get(2).copied().filter(|b| *b < 0x80);
    match status & 0xf0 {
        0x80 => Some(MidiMessage::NoteOff {
            channel,
            number: d1?,
            value: d2?,
        }),
        0x90 => {
            let (number, value) = (d1?, d2?);
            Some(if value == 0 {
                MidiMessage::NoteOff {
                    channel,
                    number,
                    value,
                }
            } else {
                MidiMessage::NoteOn {
                    channel,
                    number,
                    value,
                }
            })
        }
        0xb0 => Some(MidiMessage::Cc {
            channel,
            number: d1?,
            value: d2?,
        }),
        0xc0 => Some(MidiMessage::Program {
            channel,
            number: d1?,
        }),
        _ => None,
    }
}

/// A port's name without the ALSA client and port numbers at its end (`nanoPAD2 MIDI 1 24:0` →
/// `nanoPAD2 MIDI 1`), which change when the controller is plugged in again; mappings keep it.
pub fn clean_name(name: &str) -> String {
    let n = name.trim();
    if let Some((head, tail)) = n.rsplit_once(' ') {
        if let Some((a, b)) = tail.split_once(':') {
            let digits = |s: &str| !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit());
            if digits(a) && digits(b) {
                return head.trim_end().to_string();
            }
        }
    }
    n.to_string()
}

/// A port left out of the lists: Oriel's own, and Linux's "Midi Through".
fn ignored(name: &str) -> bool {
    name.contains(CLIENT) || name.starts_with("Midi Through")
}

/// A MIDI port, as the frontend lists it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MidiPortInfo {
    /// Its name (unique: a second controller of the same name gets " 2").
    pub name: String,
    /// An output of the same name exists (feedback lights).
    pub feedback: bool,
    /// Oriel has it open (only the inputs the mappings use are, or every input while Settings ▸
    /// Controllers is open: on Windows an open input is Oriel's alone).
    pub listening: bool,
}

/// Names made unique in order (`X`, `X 2`, `X 3`).
fn unique(names: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut seen: HashMap<String, usize> = HashMap::new();
    names
        .into_iter()
        .map(|n| {
            let c = seen.entry(n.clone()).or_insert(0);
            *c += 1;
            if *c == 1 {
                n
            } else {
                format!("{n} {c}")
            }
        })
        .collect()
}

/// What the MIDI thread is asked to do.
pub enum MidiCmd {
    /// Bytes for the output named like an input (feedback).
    Send(String, Vec<u8>),
    /// The inputs to listen to (`None`: every input).
    Listen(Option<Vec<String>>),
}

/// Whether input `name` is wanted.
fn wanted(listen: &Option<Vec<String>>, name: &str) -> bool {
    listen.as_ref().is_none_or(|l| l.iter().any(|n| n == name))
}

const SCAN_EVERY: Duration = Duration::from_secs(2);

/// Lists the inputs and listens to the wanted ones until the command channel closes.
pub fn run(rx: Receiver<MidiCmd>, sink: Sink) {
    // No input until the frontend says which (it does at once).
    let mut listen: Option<Vec<String>> = Some(Vec::new());
    let mut inputs: HashMap<String, MidiInputConnection<()>> = HashMap::new();
    let mut outputs: HashMap<String, MidiOutputConnection> = HashMap::new();
    let mut listed: Vec<MidiPortInfo> = Vec::new();
    let mut problem: Option<String> = None;
    // Kept for listing (their lists are read again each time).
    let mut lister: Option<(MidiInput, MidiOutput)> = None;
    loop {
        if lister.is_none() {
            match (
                MidiInput::new(&format!("{CLIENT} list")),
                MidiOutput::new(&format!("{CLIENT} list")),
            ) {
                (Ok(i), Ok(o)) => lister = Some((i, o)),
                (Err(e), _) => report(&sink, &mut problem, format!("MIDI is not available: {e}")),
                (_, Err(e)) => report(&sink, &mut problem, format!("MIDI is not available: {e}")),
            }
        }
        if let Some((min, mout)) = &lister {
            let ports: Vec<_> = min
                .ports()
                .into_iter()
                .filter_map(|p| min.port_name(&p).ok().map(|n| (p, n)))
                .filter(|(_, n)| !ignored(n))
                .collect();
            let names = unique(ports.iter().map(|(_, n)| clean_name(n)));
            let outs: Vec<String> = mout
                .ports()
                .iter()
                .filter_map(|p| mout.port_name(p).ok())
                .filter(|n| !ignored(n))
                .map(|n| clean_name(&n))
                .collect();
            // Gone, or no longer wanted.
            inputs.retain(|name, _| names.contains(name) && wanted(&listen, name));
            outputs.retain(|name, _| outs.contains(name));
            // New.
            for ((port, _), name) in ports.iter().zip(&names) {
                if inputs.contains_key(name) || !wanted(&listen, name) {
                    continue;
                }
                let Ok(input) = MidiInput::new(CLIENT) else {
                    continue;
                };
                let (s, n) = (sink.clone(), name.clone());
                let conn = input.connect(
                    port,
                    &format!("{CLIENT} input"),
                    move |_, bytes, _| {
                        if let Some(m) = parse(bytes) {
                            s.midi(&n, m);
                        }
                    },
                    (),
                );
                match conn {
                    Ok(c) => {
                        inputs.insert(name.clone(), c);
                    }
                    Err(e) => report(&sink, &mut problem, format!("{name} can't be opened: {e}")),
                }
            }
            let now: Vec<MidiPortInfo> = names
                .iter()
                .map(|n| MidiPortInfo {
                    name: n.clone(),
                    feedback: outs.contains(n),
                    listening: inputs.contains_key(n),
                })
                .collect();
            if now != listed {
                listed = now;
                sink.midi_ports(listed.clone());
            }
        }
        let until = Instant::now() + SCAN_EVERY;
        loop {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            match rx.recv_timeout(left) {
                Ok(MidiCmd::Send(name, bytes)) => send(&mut outputs, &name, &bytes),
                Ok(MidiCmd::Listen(l)) => {
                    if l != listen {
                        listen = l;
                        // Look again now (learning starts at once).
                        break;
                    }
                }
                Err(RecvTimeoutError::Timeout) => break,
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }
}

/// Tells the frontend about a problem once (until another one).
fn report(sink: &Sink, last: &mut Option<String>, msg: String) {
    if last.as_deref() != Some(&msg) {
        sink.problem("midi", msg.clone());
        *last = Some(msg);
    }
}

/// Sends to the output named `name`, opening it the first time.
fn send(outputs: &mut HashMap<String, MidiOutputConnection>, name: &str, bytes: &[u8]) {
    if !outputs.contains_key(name) {
        let Ok(out) = MidiOutput::new(CLIENT) else {
            return;
        };
        let port = out.ports().into_iter().find(|p| {
            out.port_name(p)
                .is_ok_and(|n| !ignored(&n) && clean_name(&n) == name)
        });
        let Some(port) = port else { return };
        match out.connect(&port, &format!("{CLIENT} feedback")) {
            Ok(c) => {
                outputs.insert(name.to_string(), c);
            }
            Err(_) => return,
        }
    }
    if let Some(c) = outputs.get_mut(name) {
        if c.send(bytes).is_err() {
            outputs.remove(name);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_are_parsed() {
        assert_eq!(
            parse(&[0x90, 60, 100]),
            Some(MidiMessage::NoteOn {
                channel: 1,
                number: 60,
                value: 100
            })
        );
        // Note on with velocity 0 is a release.
        assert_eq!(
            parse(&[0x93, 36, 0]),
            Some(MidiMessage::NoteOff {
                channel: 4,
                number: 36,
                value: 0
            })
        );
        assert_eq!(
            parse(&[0x8f, 36, 64]),
            Some(MidiMessage::NoteOff {
                channel: 16,
                number: 36,
                value: 64
            })
        );
        assert_eq!(
            parse(&[0xb0, 7, 127]),
            Some(MidiMessage::Cc {
                channel: 1,
                number: 7,
                value: 127
            })
        );
        assert_eq!(
            parse(&[0xc2, 5]),
            Some(MidiMessage::Program {
                channel: 3,
                number: 5
            })
        );
        // Clock, SysEx, aftertouch, pitch bend, short or bad data: nothing.
        for b in [
            &[0xf8][..],
            &[0xf0, 0x7e, 0xf7],
            &[0xa0, 60, 10],
            &[0xe0, 0, 64],
            &[0x90, 60],
            &[0x90, 0x80, 1],
            &[],
            &[60, 100],
        ] {
            assert_eq!(parse(b), None, "{b:?}");
        }
    }

    #[test]
    fn messages_serialise_for_the_frontend() {
        let j = serde_json::to_value(MidiMessage::Cc {
            channel: 2,
            number: 7,
            value: 64,
        })
        .unwrap();
        assert_eq!(
            j,
            serde_json::json!({"kind": "cc", "channel": 2, "number": 7, "value": 64})
        );
        let j = serde_json::to_value(MidiMessage::NoteOn {
            channel: 1,
            number: 1,
            value: 1,
        })
        .unwrap();
        assert_eq!(j["kind"], "noteOn");
    }

    #[test]
    fn port_names_are_cleaned_and_made_unique() {
        assert_eq!(
            clean_name("nanoPAD2:nanoPAD2 MIDI 1 24:0"),
            "nanoPAD2:nanoPAD2 MIDI 1"
        );
        assert_eq!(clean_name("APC mini"), "APC mini");
        assert_eq!(clean_name("Pads 1:x"), "Pads 1:x");
        assert_eq!(
            unique(["A".to_string(), "B".to_string(), "A".to_string()]),
            vec!["A", "B", "A 2"]
        );
        assert!(ignored("Vesper Oriel:Vesper Oriel input 130:0"));
        assert!(ignored("Midi Through:Midi Through Port-0 14:0"));
        assert!(!ignored("Launchpad Mini"));
        assert!(wanted(&None, "Pads"));
        assert!(wanted(&Some(vec!["Pads".into()]), "Pads"));
        assert!(!wanted(&Some(vec!["Keys".into()]), "Pads"));
        assert!(!wanted(&Some(vec![]), "Pads"));
    }
}
