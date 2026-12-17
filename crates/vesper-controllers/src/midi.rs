//! MIDI inputs (midir: ALSA on Linux, WinMM on Windows): the inputs are listed (plugged in and
//! out found by looking every two seconds) and the ones the frontend wants are listened to; their
//! note on and off, control change and program change go to the frontend. A note on sent back to the output of the same name lights a
//! controller's pad (feedback: velocity 127 for active, 0 for off).

use std::collections::HashMap;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

use midir::{MidiInput, MidiInputConnection, MidiOutput, MidiOutputConnection};
use serde::Serialize;

use crate::Sink;

/// The names the Vesper apps give themselves to the system's MIDI ([`crate::Sink::new`]'s
/// `client`): their own ports are left out of the lists (an app's, and another Vesper app's on
/// the same computer).
const VESPER_CLIENTS: &[&str] = &["Vesper Oriel", "Vesper Transept"];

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
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit());
    if let Some((head, tail)) = n.rsplit_once(' ')
        && let Some((a, b)) = tail.split_once(':')
        && digits(a)
        && digits(b)
    {
        return head.trim_end().to_string();
    }
    n.to_string()
}

/// A port left out of the lists: a Vesper app's own, and Linux's "Midi Through".
fn ignored(name: &str) -> bool {
    VESPER_CLIENTS.iter().any(|c| name.contains(c)) || name.starts_with("Midi Through")
}

/// A MIDI port, as the frontend lists it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MidiPortInfo {
    /// Its name (unique: a second controller of the same name gets " 2").
    pub name: String,
    /// An output of the same name exists (feedback lights).
    pub feedback: bool,
    /// The app has it open (only the inputs the mappings use are, or every input while Settings ▸
    /// Controllers is open: on Windows an open input is the app's alone).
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
            if *c == 1 { n } else { format!("{n} {c}") }
        })
        .collect()
}

/// The outputs' names, port by port (`None`: unreadable or ignored), cleaned and made unique
/// in order as the inputs' are: two controllers alike are `X` and `X 2` both ways.
fn output_names(raw: impl IntoIterator<Item = Option<String>>) -> Vec<Option<String>> {
    let raw: Vec<Option<String>> = raw
        .into_iter()
        .map(|n| n.filter(|n| !ignored(n)).map(|n| clean_name(&n)))
        .collect();
    let mut named = unique(raw.iter().flatten().cloned()).into_iter();
    raw.into_iter()
        .map(|n| n.and_then(|_| named.next()))
        .collect()
}

/// A message [`crate::Controllers::midi_send`] sends: a note, control change or program
/// change of exactly its length (3 bytes, a program change 2).
pub fn sendable(bytes: &[u8]) -> bool {
    let Some(status) = bytes.first() else {
        return false;
    };
    let len = if status & 0xf0 == 0xc0 { 2 } else { 3 };
    parse(bytes).is_some() && bytes.len() == len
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
    let client = sink.client;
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
                MidiInput::new(&format!("{client} list")),
                MidiOutput::new(&format!("{client} list")),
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
            // Named as the inputs are (two controllers alike: `X`, `X 2`).
            let outs: Vec<String> =
                output_names(mout.ports().iter().map(|p| mout.port_name(p).ok()))
                    .into_iter()
                    .flatten()
                    .collect();
            // Gone, or no longer wanted.
            inputs.retain(|name, _| names.contains(name) && wanted(&listen, name));
            outputs.retain(|name, _| outs.contains(name));
            // New.
            for ((port, _), name) in ports.iter().zip(&names) {
                if inputs.contains_key(name) || !wanted(&listen, name) {
                    continue;
                }
                let Ok(input) = MidiInput::new(client) else {
                    continue;
                };
                let (s, n) = (sink.clone(), name.clone());
                let conn = input.connect(
                    port,
                    &format!("{client} input"),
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
                Ok(MidiCmd::Send(name, bytes)) => send(client, &mut outputs, &name, &bytes),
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
fn send(
    client: &str,
    outputs: &mut HashMap<String, MidiOutputConnection>,
    name: &str,
    bytes: &[u8],
) {
    if !outputs.contains_key(name) {
        let Ok(out) = MidiOutput::new(client) else {
            return;
        };
        let ports = out.ports();
        let names = output_names(ports.iter().map(|p| out.port_name(p).ok()));
        let Some(port) = names
            .iter()
            .position(|n| n.as_deref() == Some(name))
            .and_then(|i| ports.get(i))
        else {
            return;
        };
        match out.connect(port, &format!("{client} feedback")) {
            Ok(c) => {
                outputs.insert(name.to_string(), c);
            }
            Err(_) => return,
        }
    }
    if let Some(c) = outputs.get_mut(name)
        && c.send(bytes).is_err()
    {
        outputs.remove(name);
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
        assert!(ignored("Vesper Transept:Vesper Transept input 131:0"));
        assert!(ignored("Midi Through:Midi Through Port-0 14:0"));
        assert!(!ignored("Launchpad Mini"));
        assert!(wanted(&None, "Pads"));
        assert!(wanted(&Some(vec!["Pads".into()]), "Pads"));
        assert!(!wanted(&Some(vec!["Keys".into()]), "Pads"));
        assert!(!wanted(&Some(vec![]), "Pads"));
    }

    /// Two controllers alike: their outputs are `X` and `X 2` as their inputs are, so the
    /// second one's lights reach the second one.
    #[test]
    fn outputs_are_named_unique_like_inputs() {
        let names = output_names([
            Some("Pads:Pads MIDI 1 24:0".to_string()),
            Some("Midi Through:Midi Through Port-0 14:0".to_string()),
            None,
            Some("Pads:Pads MIDI 1 28:0".to_string()),
        ]);
        assert_eq!(
            names,
            vec![
                Some("Pads:Pads MIDI 1".to_string()),
                None,
                None,
                Some("Pads:Pads MIDI 1 2".to_string())
            ]
        );
        let inputs = unique([
            "Pads:Pads MIDI 1".to_string(),
            "Pads:Pads MIDI 1".to_string(),
        ]);
        assert_eq!(inputs[1], names[3].clone().unwrap());
    }

    /// Only whole messages are sent: a program change is two bytes, the others three.
    #[test]
    fn only_whole_messages_are_sendable() {
        assert!(sendable(&[0x90, 60, 100]));
        assert!(sendable(&[0xb0, 7, 127]));
        assert!(sendable(&[0xc2, 5]));
        assert!(!sendable(&[0xc2, 5, 7]), "a program change of 3 bytes");
        assert!(!sendable(&[0x90, 60, 100, 1]));
        assert!(!sendable(&[0x90, 60]));
        assert!(!sendable(&[]));
    }
}
