//! The box's state folder: `screens.json` keeps every screen's number, feed and settings by
//! connector name (`HDMI-A-1`), so a box shows its feeds at boot without asking anyone and
//! keeps a screen's settings while its display is unplugged.
//!
//! Written atomically (a temporary file beside it, flushed, then renamed over it): a power
//! cut leaves the old file or the new one, never half of one. A damaged file is set aside
//! (`screens.json.bad`) and the box starts with no feeds rather than not at all.

use protocol::mosaic_box::BoxScreenSettings;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// The file's name in the state folder.
pub const SCREENS_FILE: &str = "screens.json";

/// The loopback `POST join`'s secret in the state folder (made at each start of the service,
/// readable by its user and root alone: [`crate::api::local_only`]).
pub const LOOPBACK_SECRET_FILE: &str = "loopback-secret";

/// The state folder on this platform (overridable with `--state`).
pub fn default_state_dir() -> PathBuf {
    #[cfg(windows)]
    {
        std::env::var_os("ProgramData")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(r"C:\ProgramData"))
            .join("Vesper Mosaic Display")
    }
    #[cfg(not(windows))]
    {
        PathBuf::from("/var/lib/vesper-mosaic-display")
    }
}

/// One screen as kept.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedScreen {
    /// Its number on the box, from 1 (kept, so numbers don't move when a display goes).
    pub number: u32,
    /// The source it shows (`HOST (name)`; none: nothing).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub feed: Option<String>,
    /// Its settings.
    #[serde(default)]
    pub settings: BoxScreenSettings,
}

/// The whole file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScreensFile {
    /// The file's format (1).
    pub version: u32,
    /// The screens by connector name.
    #[serde(default)]
    pub screens: BTreeMap<String, SavedScreen>,
}

impl Default for ScreensFile {
    fn default() -> Self {
        ScreensFile {
            version: 1,
            screens: BTreeMap::new(),
        }
    }
}

impl ScreensFile {
    /// The screen of `connector`, numbered after the others when it is new.
    pub fn entry(&mut self, connector: &str) -> &mut SavedScreen {
        if !self.screens.contains_key(connector) {
            let number = self.screens.values().map(|s| s.number).max().unwrap_or(0) + 1;
            self.screens.insert(
                connector.to_string(),
                SavedScreen {
                    number,
                    ..Default::default()
                },
            );
        }
        self.screens.get_mut(connector).expect("just inserted")
    }

    /// The connector of screen `number`.
    pub fn connector_of(&self, number: u32) -> Option<&str> {
        self.screens
            .iter()
            .find(|(_, s)| s.number == number)
            .map(|(c, _)| c.as_str())
    }
}

/// Reads `path` (missing: empty). A file that doesn't parse is renamed to `<path>.bad` and an
/// empty one used, with a warning.
pub fn load(path: &Path) -> ScreensFile {
    let bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return ScreensFile::default(),
        Err(e) => {
            tracing::warn!("{}: {e}: starting without saved screens", path.display());
            return ScreensFile::default();
        }
    };
    match serde_json::from_slice::<ScreensFile>(&bytes) {
        Ok(f) => f,
        Err(e) => {
            let bad = path.with_extension("json.bad");
            tracing::warn!(
                "{} is damaged ({e}): set aside as {}, starting without saved screens",
                path.display(),
                bad.display()
            );
            let _ = std::fs::rename(path, &bad);
            ScreensFile::default()
        }
    }
}

/// Writes `file` to `path` atomically.
pub fn save(path: &Path, file: &ScreensFile) -> io::Result<()> {
    let json = serde_json::to_vec_pretty(file).map_err(io::Error::other)?;
    write_atomic(path, &json)
}

/// Writes `bytes` to a temporary file beside `path`, flushes it and renames it over `path`.
/// Each call has a temporary file of its own (`<path>.<pid>.<n>.tmp`), so writes running at
/// once never share one; which of them ends up in `path` is the caller's to order.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    write_atomic_mode(path, bytes, false)
}

/// [`write_atomic`] for a file only its owner may read (mode 0600 on Unix from the start).
pub fn write_private(path: &Path, bytes: &[u8]) -> io::Result<()> {
    write_atomic_mode(path, bytes, true)
}

fn write_atomic_mode(path: &Path, bytes: &[u8], private: bool) -> io::Result<()> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(format!(
        ".{}.{}.tmp",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let tmp = PathBuf::from(tmp);
    let written = (|| {
        let mut o = std::fs::OpenOptions::new();
        o.write(true).create_new(true);
        #[cfg(unix)]
        if private {
            use std::os::unix::fs::OpenOptionsExt;
            o.mode(0o600);
        }
        #[cfg(not(unix))]
        let _ = private;
        let mut f = o.open(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        std::fs::rename(&tmp, path)
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    written
}

/// Whether `name` is one of [`write_atomic`]'s temporary files (`<name>.<pid>.<n>.tmp`).
fn is_temp_name(name: &str) -> bool {
    let Some(rest) = name.strip_suffix(".tmp") else {
        return false;
    };
    let mut parts = rest.rsplitn(3, '.');
    let digits =
        |s: Option<&str>| s.is_some_and(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()));
    digits(parts.next()) && digits(parts.next()) && parts.next().is_some_and(|s| !s.is_empty())
}

/// Removes [`write_atomic`]'s temporary files left in `dir` by a crash or power cut (older
/// than `age`, so a write running now in another process keeps its own). The number removed.
pub fn clean_temp(dir: &Path, age: std::time::Duration) -> usize {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    let mut removed = 0;
    for e in entries.flatten() {
        let name = e.file_name();
        if !name.to_str().is_some_and(is_temp_name) {
            continue;
        }
        let old = e
            .metadata()
            .ok()
            .filter(|m| m.is_file())
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|a| a >= age);
        if old && std::fs::remove_file(e.path()).is_ok() {
            removed += 1;
        }
    }
    if removed > 0 {
        tracing::info!(
            "{}: removed {removed} temporary file(s) left by an earlier run",
            dir.display()
        );
    }
    removed
}

/// [`clean_temp`] in every folder of `state_dir` the box saves to with [`write_atomic`]: the
/// state folder itself, the media store's and the slideshows' (with their stills). Folders of
/// others in it (the hosted IDN Node's) are left alone. The number removed.
pub fn clean_temp_all(state_dir: &Path, age: std::time::Duration) -> usize {
    let slideshow = state_dir.join(crate::slideshow::FOLDER);
    [
        state_dir.to_path_buf(),
        state_dir.join(crate::media_store::MEDIA_DIR),
        slideshow.join(crate::slideshow::STILLS),
        slideshow,
    ]
    .iter()
    .map(|d| clean_temp(d, age))
    .sum()
}

#[cfg(test)]
mod tests {
    use super::*;
    use protocol::mosaic::MosaicFit;

    /// Temporary files a crash left are removed at the next start; a write running now, and
    /// other files, are left alone (R10 B3-3).
    #[test]
    fn temporary_files_left_by_a_crash_are_removed() {
        let d = dir("leftovers");
        let old = std::time::SystemTime::now() - std::time::Duration::from_secs(600);
        for name in [
            "screens.json.4242.0.tmp",
            "machine-id.17.3.tmp",
            "screens.json.4242.1.tmp",
        ] {
            let f = std::fs::File::create(d.join(name)).unwrap();
            f.set_modified(old).unwrap();
        }
        std::fs::write(d.join("screens.json.99.0.tmp"), b"a write running now").unwrap();
        for keep in ["screens.json", "notes.tmp", "a.b.tmp", "x.1.y.tmp"] {
            let f = std::fs::File::create(d.join(keep)).unwrap();
            f.set_modified(old).unwrap();
        }
        assert_eq!(clean_temp(&d, std::time::Duration::from_secs(60)), 3);
        let mut left: Vec<String> = std::fs::read_dir(&d)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        left.sort();
        assert_eq!(
            left,
            [
                "a.b.tmp",
                "notes.tmp",
                "screens.json",
                "screens.json.99.0.tmp",
                "x.1.y.tmp"
            ]
        );
        assert_eq!(
            clean_temp(Path::new("/nonexistent-vesper"), Default::default()),
            0
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn temporary_files_in_the_media_and_slideshow_folders_are_removed() {
        let d = dir("leftovers-all");
        let old = std::time::SystemTime::now() - std::time::Duration::from_secs(600);
        let media = d.join(crate::media_store::MEDIA_DIR);
        let slideshow = d.join(crate::slideshow::FOLDER);
        let stills = slideshow.join(crate::slideshow::STILLS);
        let other = d.join("someone-elses");
        for f in [&media, &stills, &other] {
            std::fs::create_dir_all(f).unwrap();
        }
        for (folder, name) in [
            (&d, "screens.json.1.0.tmp"),
            (&media, "logo.png.4242.0.tmp"),
            (&stills, "ab12.png.4242.1.tmp"),
            (&slideshow, "slideshows.json.4242.2.tmp"),
            (&other, "theirs.json.4242.3.tmp"),
        ] {
            let f = std::fs::File::create(folder.join(name)).unwrap();
            f.set_modified(old).unwrap();
        }
        std::fs::write(media.join("logo.png"), b"kept").unwrap();
        assert_eq!(clean_temp_all(&d, std::time::Duration::from_secs(60)), 4);
        assert!(media.join("logo.png").is_file());
        assert!(other.join("theirs.json.4242.3.tmp").is_file());
        assert_eq!(std::fs::read_dir(&stills).unwrap().count(), 0);
        assert_eq!(clean_temp_all(&d.join("missing"), Default::default()), 0);
        let _ = std::fs::remove_dir_all(&d);
    }

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "vesper-mosaic-display-state-{name}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn screens_round_trip_through_the_file() {
        let d = dir("round-trip");
        let path = d.join(SCREENS_FILE);
        assert_eq!(load(&path), ScreensFile::default(), "missing: empty");

        let mut f = ScreensFile::default();
        f.entry("HDMI-A-1").feed = Some("STUDIO (Program)".into());
        f.entry("DP-1").settings.mosaic.fit = MosaicFit::Fill;
        f.entry("DP-1").settings.mosaic.rotation = 90;
        save(&path, &f).unwrap();
        assert_eq!(
            std::fs::read_dir(&d).unwrap().count(),
            1,
            "no temporary file left"
        );

        let back = load(&path);
        assert_eq!(back, f);
        assert_eq!(back.screens["HDMI-A-1"].number, 1);
        assert_eq!(back.screens["DP-1"].number, 2);
        assert_eq!(back.connector_of(2), Some("DP-1"));
        assert_eq!(back.connector_of(3), None);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn writes_at_once_never_mix_or_fail() {
        let d = dir("at-once");
        let path = d.join(SCREENS_FILE);
        // Contents of different lengths: a shared temporary file would mix them (or a rename
        // would find it gone).
        let threads: Vec<_> = (0..8usize)
            .map(|t| {
                let path = path.clone();
                std::thread::spawn(move || {
                    let bytes = vec![b'a' + t as u8; 1000 + t * 997];
                    for _ in 0..40 {
                        write_atomic(&path, &bytes).unwrap();
                    }
                })
            })
            .collect();
        for t in threads {
            t.join().unwrap();
        }
        let back = std::fs::read(&path).unwrap();
        let t = (back[0] - b'a') as usize;
        assert_eq!(
            back,
            vec![back[0]; 1000 + t * 997],
            "one write's bytes, whole"
        );
        assert_eq!(
            std::fs::read_dir(&d).unwrap().count(),
            1,
            "no temporary file left"
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    #[cfg(unix)]
    #[test]
    fn private_files_are_the_owners_alone() {
        use std::os::unix::fs::PermissionsExt;
        let d = dir("private");
        let p = d.join(LOOPBACK_SECRET_FILE);
        write_private(&p, b"s1").unwrap();
        write_private(&p, b"s2").unwrap();
        assert_eq!(std::fs::read(&p).unwrap(), b"s2");
        assert_eq!(
            std::fs::metadata(&p).unwrap().permissions().mode() & 0o777,
            0o600
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn numbers_stay_when_a_screen_goes_and_new_ones_come_after() {
        let mut f = ScreensFile::default();
        f.entry("HDMI-A-1");
        f.entry("HDMI-A-2");
        f.screens.remove("HDMI-A-1");
        assert_eq!(f.entry("DP-1").number, 3);
        assert_eq!(f.entry("HDMI-A-2").number, 2);
    }

    #[test]
    fn a_damaged_file_is_set_aside() {
        let d = dir("damaged");
        let path = d.join(SCREENS_FILE);
        std::fs::write(&path, b"{ not json").unwrap();
        assert_eq!(load(&path), ScreensFile::default());
        assert!(d.join("screens.json.bad").exists());
        assert!(!path.exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn older_or_partial_files_still_load() {
        let d = dir("partial");
        let path = d.join(SCREENS_FILE);
        std::fs::write(
            &path,
            br#"{"version":1,"screens":{"HDMI-A-1":{"number":1,"feed":"A (B)"}}}"#,
        )
        .unwrap();
        let f = load(&path);
        assert_eq!(f.screens["HDMI-A-1"].feed.as_deref(), Some("A (B)"));
        assert_eq!(f.screens["HDMI-A-1"].settings, BoxScreenSettings::default());
        let _ = std::fs::remove_dir_all(&d);
    }
}
