//! Running a product's NSIS uninstaller (Windows) so that the Launcher waits for it.
//!
//! Started as `uninstall.exe /S`, an NSIS uninstaller copies itself to `%TEMP%`, starts that
//! copy and exits with code 0 at once: the Launcher would mark the product removed while it is
//! still being removed, and never see a failure (R11 B5-2). With `_?=<install folder>` it runs
//! in place, waits, and its exit code is the real one; it then can't delete itself, so
//! [`finish`] deletes it and the folder if nothing else is left.

use std::path::Path;
use std::process::Command;

/// The command that runs `uninstaller` silently, in place, until it is done. Its install
/// folder is the uninstaller's own folder. `_?=` must come last and unquoted (NSIS takes the
/// rest of the command line as the folder, spaces and all).
pub fn command(uninstaller: &Path) -> Command {
    let folder = uninstaller.parent().unwrap_or(Path::new("."));
    let mut c = Command::new(uninstaller);
    c.arg("/S");
    let in_place = format!("_?={}", folder.display());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.raw_arg(in_place);
    }
    #[cfg(not(windows))]
    c.arg(in_place);
    c
}

/// After a successful [`command`]: the uninstaller itself deleted, then its folder if empty.
pub fn finish(uninstaller: &Path) {
    if let Err(e) = std::fs::remove_file(uninstaller)
        && e.kind() != std::io::ErrorKind::NotFound
    {
        tracing::warn!("can't delete {}: {e}", uninstaller.display());
    }
    if let Some(folder) = uninstaller.parent() {
        // Only an empty folder: anything else left there stays.
        let _ = std::fs::remove_dir(folder);
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn fake(dir: &Path, body: &str) -> std::path::PathBuf {
        std::fs::create_dir_all(dir).unwrap();
        let u = dir.join("uninstall.exe");
        std::fs::write(&u, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&u, std::fs::Permissions::from_mode(0o755)).unwrap();
        u
    }

    /// The uninstaller runs in place (`/S _?=<its folder>`), so its exit code is the real one;
    /// it is deleted afterwards, with its folder once empty.
    #[test]
    fn the_uninstaller_runs_in_place_and_is_deleted_after() {
        let root = std::env::temp_dir().join(format!("vesper-uninst-{}", uuid::Uuid::new_v4()));
        let dir = root.join("Vesper Oriel");
        let log = root.join("args");
        let u = fake(
            &dir,
            &format!(
                "printf '%s\\n' \"$@\" > '{}'\nrm -f \"$(dirname \"$0\")/app.exe\"",
                log.display()
            ),
        );
        std::fs::write(dir.join("app.exe"), "").unwrap();
        let out = command(&u).output().unwrap();
        assert!(out.status.success());
        assert_eq!(
            std::fs::read_to_string(&log).unwrap(),
            format!("/S\n_?={}\n", dir.display())
        );
        finish(&u);
        assert!(
            !dir.exists(),
            "the uninstaller and the empty folder deleted"
        );

        // A failure is seen; what is left in the folder stays.
        let u = fake(&dir, "exit 2");
        std::fs::write(dir.join("locked.dll"), "").unwrap();
        assert_eq!(command(&u).output().unwrap().status.code(), Some(2));
        finish(&u);
        assert!(!u.exists() && dir.join("locked.dll").exists());
        let _ = std::fs::remove_dir_all(&root);
    }
}
