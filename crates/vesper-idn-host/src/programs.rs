//! IDN's programs folder and the helper programs Vesper ships in it (`docs/PACKAGING.md`,
//! "IDN's helper programs").
//!
//! Some of IDN's parts in the server run one of IDN's own programs rather than run in the
//! process (IDN's `docs/HOSTING.md`, "IDN's programs beside yours"): IDN Voice's channels as
//! sources (`voice-out`, the phones' talkback into the desk) and its in-ear feeds, and the Site
//! Manager's site media, run `idn-codec`; IDN's library (details, thumbnails, preview copies)
//! and the offline desk's MP3, Opus and FLAC exports run FFmpeg's `ffmpeg` and `ffprobe`. IDN
//! looks for them in **its programs folder only** (not the `PATH`): the folder a host sets
//! (`idn_common::paths::set_programs_dir`, once per process), else the folder of the process's
//! executable. IDN Voice looks once, when it starts, so the folder is set before anything of
//! IDN starts: [`init`], first thing in the server's `main`.
//!
//! Where it is ([`resolve`]):
//!
//! 1. `--idn-programs DIR` or the environment variable [`ENV`] (a folder someone chose);
//! 2. on Linux, the package's folder, [`PACKAGE_DIR`] under the program's prefix
//!    (`/usr/bin/vesper` → `/usr/lib/vesper/idn/bin`, with FFmpeg's libraries in
//!    `/usr/lib/vesper/idn/lib`, the layout IDN's Linux programs expect). Never on Windows:
//!    an install at a drive's top folder (`C:\Vesper\vesper.exe`) would have the service,
//!    running as SYSTEM, look in `C:\lib\vesper\idn\bin`, a folder any user can make;
//! 3. else the program's own folder: the Windows install folder (`idn-codec.exe`, `ffmpeg.exe`
//!    and `ffprobe.exe` beside `vesper.exe` and the FFmpeg DLLs they share with it), and a
//!    development build's `target/<profile>/`.
//!
//! [`check`] says which helpers are there and what stops working without each, for the IDN
//! doctor and the server's log.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// The environment variable naming IDN's programs folder (as `--idn-programs`).
pub const ENV: &str = "VESPER_IDN_PROGRAMS";

/// IDN's programs folder in the Linux package, relative to the prefix the `vesper` program is
/// in (`/usr`). Looked for on Unix only ([`resolve`]).
pub const PACKAGE_DIR: &str = "lib/vesper/idn/bin";

/// Where a helper program is looked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// IDN's programs folder.
    Programs,
    /// Beside the server's own program (the desk's plugin host: IDN's desk looks there).
    BesideServer,
    /// rclone: `IDN_RCLONE` when set, else IDN's programs folder.
    Rclone,
}

/// One of IDN's helper programs the server ships.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Helper {
    /// Its name, without `.exe`.
    pub name: &'static str,
    /// Where it is looked for.
    pub place: Place,
    /// What stops working without it, for people.
    pub without: &'static str,
}

/// The helpers, in the order the doctor lists them.
pub const HELPERS: &[Helper] = &[
    Helper {
        name: "idn-codec",
        place: Place::Programs,
        without: "IDN Voice can't bring the phones' talkback into the sound desk or feed in-ear \
                  mixes to phones, and site media (pictures and sound for machines off site) \
                  doesn't run",
    },
    Helper {
        name: "ffmpeg",
        place: Place::Programs,
        without: "IDN's library makes no thumbnails or preview copies, and the offline desk \
                  can't export MP3, Opus or FLAC",
    },
    Helper {
        name: "ffprobe",
        place: Place::Programs,
        without: "IDN's library lists files without their details (length, size, codecs)",
    },
    Helper {
        name: "rclone",
        place: Place::Rclone,
        without: "cloud backup can't copy anything",
    },
    Helper {
        name: "idn-plugin-host",
        place: Place::BesideServer,
        without: "the sound desk's plugins (CLAP, VST3) don't load; channels play without them",
    },
];

/// A helper and where it was found (`None`: missing).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub helper: Helper,
    pub path: Option<PathBuf>,
}

/// IDN's programs folder for a program at `exe`: `chosen` (`--idn-programs`, else [`ENV`]'s
/// value; empty counts as unset), else (Unix only) the package's folder when the program's
/// prefix has it ([`PACKAGE_DIR`]), else the program's own folder. `None` only without any of
/// them.
pub fn resolve(chosen: Option<OsString>, exe: Option<&Path>) -> Option<PathBuf> {
    if let Some(dir) = chosen.filter(|d| !d.is_empty()) {
        return Some(PathBuf::from(dir));
    }
    let own = exe?.parent()?;
    #[cfg(unix)]
    if let Some(prefix) = own.parent() {
        let packaged = prefix.join(PACKAGE_DIR);
        if packaged.is_dir() {
            return Some(packaged);
        }
    }
    Some(own.to_path_buf())
}

/// Sets IDN's programs folder for this process ([`resolve`] from `chosen`, [`ENV`] and the
/// running program) and returns the folder IDN uses: the one set here, or one set earlier in
/// the process (IDN takes the first only). Call it before anything of IDN starts.
pub fn init(chosen: Option<PathBuf>) -> Option<PathBuf> {
    let chosen = chosen.map(OsString::from).or_else(|| std::env::var_os(ENV));
    let exe = std::env::current_exe().ok();
    if let Some(dir) = resolve(chosen, exe.as_deref()) {
        set(&dir);
    }
    dir()
}

/// Sets IDN's programs folder to `dir` (`false` when the process had one already: IDN keeps
/// the first).
pub fn set(dir: &Path) -> bool {
    idn_common::paths::set_programs_dir(dir.to_path_buf())
}

/// IDN's programs folder now: the one set, else the running program's own folder.
pub fn dir() -> Option<PathBuf> {
    idn_common::paths::programs_dir()
}

/// A program's file name on this system (`.exe` on Windows).
pub fn exe_name(name: &str) -> String {
    idn_common::paths::exe_name(name)
}

/// Which helpers are there: in `programs` (IDN's programs folder), beside the server's own
/// program in `own`, and rclone at `rclone_env` (`IDN_RCLONE`) when given, else in `programs`.
pub fn check(programs: Option<&Path>, own: Option<&Path>, rclone_env: Option<&Path>) -> Vec<Found> {
    HELPERS
        .iter()
        .map(|h| {
            let file = exe_name(h.name);
            let path = match h.place {
                Place::Programs => programs.map(|d| d.join(&file)),
                Place::BesideServer => own.map(|d| d.join(&file)),
                Place::Rclone => rclone_env
                    .map(Path::to_path_buf)
                    .or_else(|| programs.map(|d| d.join(&file))),
            };
            Found {
                helper: *h,
                path: path.filter(|p| p.is_file()),
            }
        })
        .collect()
}

/// [`check`] for this process: IDN's programs folder ([`dir`]), the running program's folder
/// and `IDN_RCLONE`.
pub fn check_here() -> Vec<Found> {
    let own = std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(Path::to_path_buf));
    let rclone = std::env::var_os("IDN_RCLONE")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from);
    check(dir().as_deref(), own.as_deref(), rclone.as_deref())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(tag: &str) -> PathBuf {
        let d =
            std::env::temp_dir().join(format!("vesper-idn-programs-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// A folder someone chose wins; an empty one counts as unset.
    #[test]
    fn a_chosen_folder_wins() {
        let root = tmp("chosen");
        let exe = root.join("bin").join("vesper");
        assert_eq!(
            resolve(Some("/opt/idn".into()), Some(&exe)),
            Some(PathBuf::from("/opt/idn"))
        );
        assert_eq!(resolve(Some("".into()), Some(&exe)), Some(root.join("bin")));
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The Linux package: `/usr/bin/vesper` → `/usr/lib/vesper/idn/bin` when it is there;
    /// otherwise (a development build) the program's own folder. On Windows the package's
    /// folder is never looked for: always the program's own.
    #[test]
    fn the_packages_folder_else_the_programs_own() {
        let root = tmp("package");
        let exe = root.join("bin").join("vesper");
        assert_eq!(resolve(None, Some(&exe)), Some(root.join("bin")));
        std::fs::create_dir_all(root.join(PACKAGE_DIR)).unwrap();
        let want = if cfg!(unix) {
            root.join("lib/vesper/idn/bin")
        } else {
            root.join("bin")
        };
        assert_eq!(resolve(None, Some(&exe)), Some(want));
        assert_eq!(resolve(None, None), None);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Each helper is looked for where IDN looks for it; a missing one says what stops working.
    #[test]
    fn helpers_are_found_where_idn_looks() {
        let root = tmp("check");
        let programs = root.join("idn");
        let own = root.join("bin");
        std::fs::create_dir_all(&programs).unwrap();
        std::fs::create_dir_all(&own).unwrap();
        std::fs::write(programs.join(exe_name("idn-codec")), b"").unwrap();
        std::fs::write(programs.join(exe_name("rclone")), b"").unwrap();
        std::fs::write(own.join(exe_name("idn-plugin-host")), b"").unwrap();
        // The plugin host in IDN's programs folder doesn't count: the desk looks beside us.
        std::fs::write(programs.join(exe_name("ffprobe")), b"").unwrap();

        let got = check(Some(&programs), Some(&own), None);
        let by = |n: &str| got.iter().find(|f| f.helper.name == n).unwrap().clone();
        assert_eq!(got.len(), HELPERS.len());
        assert_eq!(
            by("idn-codec").path,
            Some(programs.join(exe_name("idn-codec")))
        );
        assert_eq!(by("ffmpeg").path, None);
        assert!(by("ffmpeg").helper.without.contains("thumbnails"));
        assert!(by("ffprobe").path.is_some());
        assert_eq!(by("rclone").path, Some(programs.join(exe_name("rclone"))));
        assert!(by("idn-plugin-host").path.is_some());

        // IDN_RCLONE names rclone elsewhere: only that file counts.
        let elsewhere = root.join("rclone-elsewhere");
        assert_eq!(
            check(Some(&programs), Some(&own), Some(&elsewhere))
                .into_iter()
                .find(|f| f.helper.name == "rclone")
                .unwrap()
                .path,
            None
        );
        // No folder at all: nothing found, nothing panics.
        assert!(check(None, None, None).iter().all(|f| f.path.is_none()));
        let _ = std::fs::remove_dir_all(&root);
    }
}
