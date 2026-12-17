//! Stream Decks over USB HID, without Elgato's software: the models and their protocols (key
//! images in pages of HID output reports, key states in input reports, brightness and reset in
//! feature reports), and the thread that finds them (every second and a half: plugged in and
//! out) with one thread per open deck that reads its keys and writes the key images it is given.

use std::collections::HashMap;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::Duration;

use hidapi::{HidApi, HidDevice};
use serde::Serialize;

use crate::Sink;
use crate::keyimage::{self, KeyFace};

/// Elgato's USB vendor ID.
pub const VENDOR: u16 = 0x0fd9;

/// How a model's key images are encoded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImageFormat {
    /// No displays (the Pedal).
    None,
    Bmp,
    Jpeg,
}

/// A model's protocol generation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Protocol {
    /// The first Stream Deck (2017): 8191-byte image reports, pages counted from 1, keys
    /// numbered right to left in each row.
    Original,
    /// The Mini: 1024-byte image reports, pages counted from 0.
    Mini,
    /// Every later model: 1024-byte image reports with an 8-byte header.
    Gen2,
}

/// A Stream Deck model.
#[derive(Debug, PartialEq, Eq)]
pub struct Model {
    pub pid: u16,
    pub name: &'static str,
    pub cols: u8,
    pub rows: u8,
    /// Keys without a display after the grid (the Neo's two touch keys).
    pub buttons: u8,
    /// A key image's side, px (0: no displays).
    pub key_px: u32,
    pub format: ImageFormat,
    /// Counter-clockwise, degrees.
    pub rotate: u16,
    pub flip_h: bool,
    pub flip_v: bool,
    pub protocol: Protocol,
}

impl Model {
    /// Keys with a display.
    pub fn grid(&self) -> u8 {
        self.cols * self.rows
    }
    /// Every key (the grid and the extra buttons).
    pub fn keys(&self) -> u8 {
        self.grid() + self.buttons
    }
}

const fn model(
    pid: u16,
    name: &'static str,
    (cols, rows, buttons): (u8, u8, u8),
    key_px: u32,
    format: ImageFormat,
    (rotate, flip_h, flip_v): (u16, bool, bool),
    protocol: Protocol,
) -> Model {
    Model {
        pid,
        name,
        cols,
        rows,
        buttons,
        key_px,
        format,
        rotate,
        flip_h,
        flip_v,
        protocol,
    }
}

use ImageFormat::{Bmp, Jpeg};
use Protocol::{Gen2, Mini, Original};

/// The models the apps drive.
pub static MODELS: &[Model] = &[
    model(
        0x0060,
        "Stream Deck",
        (5, 3, 0),
        72,
        Bmp,
        (0, true, true),
        Original,
    ),
    model(
        0x006d,
        "Stream Deck",
        (5, 3, 0),
        72,
        Jpeg,
        (0, true, true),
        Gen2,
    ),
    model(
        0x0080,
        "Stream Deck MK.2",
        (5, 3, 0),
        72,
        Jpeg,
        (0, true, true),
        Gen2,
    ),
    model(
        0x00a5,
        "Stream Deck MK.2",
        (5, 3, 0),
        72,
        Jpeg,
        (0, true, true),
        Gen2,
    ),
    model(
        0x0063,
        "Stream Deck Mini",
        (3, 2, 0),
        80,
        Bmp,
        (90, false, true),
        Mini,
    ),
    model(
        0x0090,
        "Stream Deck Mini",
        (3, 2, 0),
        80,
        Bmp,
        (90, false, true),
        Mini,
    ),
    model(
        0x006c,
        "Stream Deck XL",
        (8, 4, 0),
        96,
        Jpeg,
        (0, true, true),
        Gen2,
    ),
    model(
        0x008f,
        "Stream Deck XL",
        (8, 4, 0),
        96,
        Jpeg,
        (0, true, true),
        Gen2,
    ),
    model(
        0x0084,
        "Stream Deck +",
        (4, 2, 0),
        120,
        Jpeg,
        (0, false, false),
        Gen2,
    ),
    model(
        0x009a,
        "Stream Deck Neo",
        (4, 2, 2),
        96,
        Jpeg,
        (0, true, true),
        Gen2,
    ),
    model(
        0x0086,
        "Stream Deck Pedal",
        (3, 1, 0),
        0,
        ImageFormat::None,
        (0, false, false),
        Gen2,
    ),
];

pub fn model_of(pid: u16) -> Option<&'static Model> {
    MODELS.iter().find(|m| m.pid == pid)
}

/// The key's number on the wire (the Original numbers each row right to left).
fn wire_key(model: &Model, key: u8) -> u8 {
    if model.protocol == Original && key < model.grid() {
        let col = key % model.cols;
        key - col + (model.cols - 1 - col)
    } else {
        key
    }
}

/// The HID output reports that put `image` on `key`.
pub fn image_reports(model: &Model, key: u8, image: &[u8]) -> Vec<Vec<u8>> {
    let key = wire_key(model, key);
    let (len, header) = match model.protocol {
        Original => (8191, 16),
        Mini => (1024, 16),
        Gen2 => (1024, 8),
    };
    let payload = len - header;
    let mut out = Vec::new();
    let chunks: Vec<&[u8]> = if image.is_empty() {
        vec![&[][..]]
    } else {
        image.chunks(payload).collect()
    };
    let n = chunks.len();
    for (page, chunk) in chunks.into_iter().enumerate() {
        let last = u8::from(page + 1 == n);
        let mut r = vec![0u8; len];
        match model.protocol {
            Original | Mini => {
                r[0] = 0x02;
                r[1] = 0x01;
                r[2] = (page + usize::from(model.protocol == Original)) as u8;
                r[4] = last;
                r[5] = key + 1;
            }
            Gen2 => {
                r[0] = 0x02;
                r[1] = 0x07;
                r[2] = key;
                r[3] = last;
                r[4..6].copy_from_slice(&(chunk.len() as u16).to_le_bytes());
                r[6..8].copy_from_slice(&(page as u16).to_le_bytes());
            }
        }
        r[header..header + chunk.len()].copy_from_slice(chunk);
        out.push(r);
    }
    out
}

/// The key states in an input report (`None`: not a key report, such as a dial's).
pub fn parse_keys(model: &Model, report: &[u8]) -> Option<Vec<bool>> {
    let n = model.keys() as usize;
    let states = match model.protocol {
        Original | Mini => {
            if report.first() != Some(&0x01) || report.len() < 1 + n {
                return None;
            }
            &report[1..1 + n]
        }
        Gen2 => {
            if report.first() != Some(&0x01) || report.get(1) != Some(&0x00) || report.len() < 4 + n
            {
                return None;
            }
            &report[4..4 + n]
        }
    };
    Some(
        (0..model.keys())
            .map(|k| states[wire_key(model, k) as usize] != 0)
            .collect(),
    )
}

/// The feature report that sets the brightness (0–100 %).
pub fn brightness_report(model: &Model, percent: u8) -> Vec<u8> {
    let p = percent.min(100);
    match model.protocol {
        Original | Mini => {
            let mut r = vec![0u8; 17];
            r[..6].copy_from_slice(&[0x05, 0x55, 0xaa, 0xd1, 0x01, p]);
            r
        }
        Gen2 => {
            let mut r = vec![0u8; 32];
            r[..3].copy_from_slice(&[0x03, 0x08, p]);
            r
        }
    }
}

/// A connected deck, as the frontend lists it.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DeckInfo {
    /// Stable across plugging in again: the model and serial number.
    pub id: String,
    pub model: &'static str,
    pub product_id: u16,
    pub serial: String,
    pub cols: u8,
    pub rows: u8,
    pub buttons: u8,
    /// A key image's side, px (0: no displays).
    pub key_px: u32,
}

/// What the deck threads are asked to do.
pub enum DeckCmd {
    /// The faces of a deck's keys (the keys not listed are left as they are).
    SetKeys(String, Vec<KeyFace>),
    Brightness(String, u8),
    /// A deck thread ended (unplugged, or a read failed).
    Gone(String),
}

enum ToDeck {
    Keys(Vec<KeyFace>),
    Brightness(u8),
}

/// How often the bus is looked at for decks plugged in or out.
const SCAN_EVERY: Duration = Duration::from_millis(1500);

/// Finds decks and runs them until the command channel closes.
pub fn run(rx: Receiver<DeckCmd>, tx: Sender<DeckCmd>, sink: Sink) {
    // Only Elgato's devices are listed (`add_devices`), not the whole bus.
    HidApi::disable_device_discovery();
    let mut api = match HidApi::new() {
        Ok(a) => a,
        Err(e) => {
            sink.problem("streamdeck", format!("USB HID is not available: {e}"));
            return;
        }
    };
    let mut open: HashMap<String, (DeckInfo, Sender<ToDeck>)> = HashMap::new();
    let mut last_error: Option<String> = None;
    loop {
        // Plugged in or out.
        if api.reset_devices().is_ok() && api.add_devices(VENDOR, 0).is_ok() {
            let mut changed = false;
            let found: Vec<_> = api
                .device_list()
                .filter_map(|d| model_of(d.product_id()).map(|m| (d.clone(), m)))
                .collect();
            for (d, m) in found {
                let serial = d
                    .serial_number()
                    .filter(|s| !s.trim().is_empty())
                    .map(str::to_string)
                    .unwrap_or_else(|| d.path().to_string_lossy().into_owned());
                let id = format!("{:04x}-{}", m.pid, serial.trim());
                if open.contains_key(&id) {
                    continue;
                }
                match d.open_device(&api) {
                    Ok(dev) => {
                        if last_error.take().is_some() {
                            sink.clear_problem("streamdeck");
                        }
                        let info = DeckInfo {
                            id: id.clone(),
                            model: m.name,
                            product_id: m.pid,
                            serial: serial.trim().to_string(),
                            cols: m.cols,
                            rows: m.rows,
                            buttons: m.buttons,
                            key_px: m.key_px,
                        };
                        let (dtx, drx) = mpsc::channel();
                        let (sink2, tx2, id2) = (sink.clone(), tx.clone(), id.clone());
                        let spawned = thread::Builder::new()
                            .name(format!("streamdeck {id}"))
                            .spawn(move || {
                                deck_thread(dev, m, &id2, drx, &sink2);
                                let _ = tx2.send(DeckCmd::Gone(id2));
                            });
                        if spawned.is_ok() {
                            open.insert(id, (info, dtx));
                            changed = true;
                        }
                    }
                    Err(e) => {
                        // Usually the permissions (Linux: the udev rule is missing).
                        let msg = format!("{} found but can't be opened: {e}", m.name);
                        if last_error.as_deref() != Some(&msg) {
                            sink.problem("streamdeck", msg.clone());
                            last_error = Some(msg);
                        }
                    }
                }
            }
            if changed {
                sink.decks(open.values().map(|(i, _)| i.clone()).collect());
            }
        }
        // Commands until the next look at the bus.
        let until = std::time::Instant::now() + SCAN_EVERY;
        loop {
            let left = until.saturating_duration_since(std::time::Instant::now());
            if left.is_zero() {
                break;
            }
            match rx.recv_timeout(left) {
                Ok(DeckCmd::SetKeys(id, keys)) => {
                    if let Some((_, t)) = open.get(&id) {
                        let _ = t.send(ToDeck::Keys(keys));
                    }
                }
                Ok(DeckCmd::Brightness(id, p)) => {
                    if let Some((_, t)) = open.get(&id) {
                        let _ = t.send(ToDeck::Brightness(p));
                    }
                }
                Ok(DeckCmd::Gone(id)) => {
                    if open.remove(&id).is_some() {
                        sink.decks(open.values().map(|(i, _)| i.clone()).collect());
                    }
                }
                Err(RecvTimeoutError::Timeout) => break,
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }
}

/// Runs one deck: its key presses go to the sink, the faces it is sent are drawn (only the keys
/// that changed). Returns when the deck is gone.
fn deck_thread(dev: HidDevice, model: &'static Model, id: &str, rx: Receiver<ToDeck>, sink: &Sink) {
    let _ = dev.send_feature_report(&brightness_report(model, 70));
    let mut shown: HashMap<u8, KeyFace> = HashMap::new();
    // Start dark: whatever the deck showed last stays otherwise.
    if model.format != ImageFormat::None {
        let black = keyimage::encode(&KeyFace::default(), model);
        for k in 0..model.grid() {
            for r in image_reports(model, k, &black) {
                if dev.write(&r).is_err() {
                    return;
                }
            }
        }
    }
    let mut states = vec![false; model.keys() as usize];
    let mut buf = [0u8; 64];
    loop {
        // What to draw, newest last.
        loop {
            match rx.try_recv() {
                Ok(ToDeck::Keys(faces)) => {
                    for f in faces {
                        if f.key >= model.grid() || model.format == ImageFormat::None {
                            continue;
                        }
                        if shown.get(&f.key) == Some(&f) {
                            continue;
                        }
                        let bytes = keyimage::encode(&f, model);
                        for r in image_reports(model, f.key, &bytes) {
                            if dev.write(&r).is_err() {
                                return;
                            }
                        }
                        shown.insert(f.key, f);
                    }
                }
                Ok(ToDeck::Brightness(p)) => {
                    let _ = dev.send_feature_report(&brightness_report(model, p));
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => return,
            }
        }
        match dev.read_timeout(&mut buf, 50) {
            Ok(0) => {}
            Ok(n) => {
                if let Some(now) = parse_keys(model, &buf[..n]) {
                    for (k, (&was, &is)) in states.iter().zip(now.iter()).enumerate() {
                        if was != is {
                            sink.key(id, k as u8, is);
                        }
                    }
                    states = now;
                }
            }
            Err(_) => return,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(pid: u16) -> &'static Model {
        model_of(pid).unwrap()
    }

    #[test]
    fn gen2_images_go_in_1024_byte_pages() {
        let img: Vec<u8> = (0..2500u32).map(|i| i as u8).collect();
        let r = image_reports(m(0x0080), 3, &img);
        assert_eq!(r.len(), 3);
        assert!(r.iter().all(|p| p.len() == 1024));
        assert_eq!(&r[0][..8], &[0x02, 0x07, 3, 0, 0xf8, 0x03, 0, 0]);
        let last_len = (2500u16 - 2 * 1016).to_le_bytes();
        assert_eq!(
            &r[2][..8],
            &[0x02, 0x07, 3, 1, last_len[0], last_len[1], 2, 0]
        );
        assert_eq!(r[1][8], img[1016]);
        // The image's bytes, in order, across the pages.
        let joined: Vec<u8> = r
            .iter()
            .flat_map(|p| {
                let len = u16::from_le_bytes([p[4], p[5]]) as usize;
                p[8..8 + len].to_vec()
            })
            .collect();
        assert_eq!(joined, img);
    }

    #[test]
    fn first_generation_pages_and_key_numbers() {
        let img = vec![7u8; 15606];
        let r = image_reports(m(0x0060), 0, &img);
        assert_eq!(r.len(), 2);
        assert!(r.iter().all(|p| p.len() == 8191));
        // Pages from 1; key 0 (top left) is the row's last on the wire.
        assert_eq!(&r[0][..6], &[0x02, 0x01, 1, 0, 0, 5]);
        assert_eq!(&r[1][..6], &[0x02, 0x01, 2, 0, 1, 5]);
        let mini = image_reports(m(0x0063), 4, &vec![1u8; 19254]);
        assert_eq!(mini.len(), 20);
        assert_eq!(&mini[0][..6], &[0x02, 0x01, 0, 0, 0, 5]);
        assert_eq!(&mini[19][..6], &[0x02, 0x01, 19, 0, 1, 5]);
    }

    #[test]
    fn key_reports_are_read() {
        // MK.2: key 6 down.
        let mut r = vec![0x01, 0x00, 15, 0x00];
        r.extend((0..15).map(|k| u8::from(k == 6)));
        let s = parse_keys(m(0x0080), &r).unwrap();
        assert_eq!(s.iter().position(|&d| d), Some(6));
        // A dial report of the Plus isn't a key report.
        assert_eq!(
            parse_keys(m(0x0084), &[0x01, 0x03, 0x05, 0x00, 1, 0, 0, 0, 0, 0, 0, 0]),
            None
        );
        // The Original: the wire's first key is the top row's last.
        let mut o = vec![0x01];
        o.extend((0..15).map(|k| u8::from(k == 0)));
        let s = parse_keys(m(0x0060), &o).unwrap();
        assert_eq!(s.iter().position(|&d| d), Some(4));
        // The Neo's touch keys come after the grid.
        let mut n = vec![0x01, 0x00, 10, 0x00];
        n.extend((0..10).map(|k| u8::from(k == 9)));
        assert_eq!(parse_keys(m(0x009a), &n).unwrap().len(), 10);
        // Too short: not read.
        assert_eq!(parse_keys(m(0x006c), &[0x01, 0x00, 32, 0x00, 1]), None);
    }

    #[test]
    fn brightness_reports() {
        assert_eq!(
            &brightness_report(m(0x0063), 50)[..6],
            &[0x05, 0x55, 0xaa, 0xd1, 0x01, 50]
        );
        let b = brightness_report(m(0x006c), 200);
        assert_eq!((b.len(), &b[..3]), (32, &[0x03, 0x08, 100][..]));
    }

    #[test]
    fn every_model_is_consistent() {
        for model in MODELS {
            assert_eq!(
                model.format == ImageFormat::None,
                model.key_px == 0,
                "{}",
                model.name
            );
            assert!(model.keys() <= 32);
        }
        let mut pids: Vec<u16> = MODELS.iter().map(|m| m.pid).collect();
        pids.sort_unstable();
        pids.dedup();
        assert_eq!(pids.len(), MODELS.len());
    }
}
