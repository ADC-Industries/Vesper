//! Files written so that a power cut leaves the old file or the new one, never a damaged one.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// Writes `bytes` to `path` atomically and durably: a temporary file in the same folder,
/// flushed to the disk, renamed over `path`, then the folder flushed (Unix), so the rename
/// is on the disk too. The folder is made when missing.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    write(path, bytes, false)
}

/// [`write_atomic`] for a secret (stream keys, the church's YouVersion key, the Codex export
/// passphrase): readable and writable by its owner only, so the bytes never exist with wider
/// permissions. Unix: created `0600`. Windows (the data folder lets every local user read):
/// created with a protected ACL from the start ([`create_private`]); on a volume without ACLs
/// (FAT, exFAT) it is saved all the same, with a logged warning.
pub fn write_atomic_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    write(path, bytes, true)
}

fn write(path: &Path, bytes: &[u8], private: bool) -> std::io::Result<()> {
    static N: AtomicU64 = AtomicU64::new(0);
    let dir = path
        .parent()
        .filter(|d| !d.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    std::fs::create_dir_all(dir)?;
    let name = path
        .file_name()
        .ok_or_else(|| std::io::Error::other(format!("{} has no file name", path.display())))?
        .to_string_lossy()
        .to_string();
    let tmp = dir.join(format!(
        ".{name}.{}-{}.tmp",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    let r = (|| {
        #[cfg(windows)]
        let mut f = if private {
            create_private(&tmp)?
        } else {
            std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&tmp)?
        };
        #[cfg(not(windows))]
        let mut f = {
            let mut o = std::fs::OpenOptions::new();
            o.write(true).create_new(true);
            #[cfg(unix)]
            if private {
                use std::os::unix::fs::OpenOptionsExt;
                o.mode(0o600);
            }
            #[cfg(not(unix))]
            let _ = private;
            o.open(&tmp)?
        };
        f.write_all(bytes)?;
        f.sync_all()?;
        drop(f);
        std::fs::rename(&tmp, path)
    })();
    if r.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    r?;
    #[cfg(unix)]
    if let Ok(d) = std::fs::File::open(dir) {
        let _ = d.sync_all();
    }
    Ok(())
}

/// Flushes the file at `path`, written before and closed since, to the disk. It is opened for
/// writing: Windows refuses to flush a file opened for reading only (`ERROR_ACCESS_DENIED`).
pub fn flush_file(path: &Path) -> std::io::Result<()> {
    open_to_flush(path)?.sync_all()
}

fn open_to_flush(path: &Path) -> std::io::Result<std::fs::File> {
    std::fs::OpenOptions::new().write(true).open(path)
}

/// The `\\?\` form of an absolute Windows path (`C:\a` → `\\?\C:\a`, `\\server\share\a` →
/// `\\?\UNC\server\share\a`), which the system takes past MAX_PATH (260 characters), as std
/// does; one already in that form, a device path and a path that isn't absolute stay as they
/// are. `abs` comes from `std::path::absolute` (no `.` or `..`, backslashes).
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
fn verbatim(abs: &str) -> String {
    let b = abs.as_bytes();
    if abs.starts_with(r"\\?\") || abs.starts_with(r"\\.\") {
        abs.to_string()
    } else if let Some(unc) = abs.strip_prefix(r"\\") {
        format!(r"\\?\UNC\{unc}")
    } else if b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && b[2] == b'\\' {
        format!(r"\\?\{abs}")
    } else {
        abs.to_string()
    }
}

/// Windows: creates `path` (a new file, for writing) with a protected ACL from the start, so
/// it is never readable by others, not even for a moment: nothing inherited from the folder
/// (where every local user may read), full control for SYSTEM, the Administrators and the
/// file's owner (the account the server runs as), no one else. A volume without ACLs (FAT,
/// exFAT) ignores them: the file is made all the same and a warning logged.
#[cfg(windows)]
pub fn create_private(path: &Path) -> std::io::Result<std::fs::File> {
    use std::os::windows::ffi::OsStrExt as _;
    use std::os::windows::io::FromRawHandle as _;
    use windows_sys::Win32::Foundation::{GENERIC_WRITE, INVALID_HANDLE_VALUE, LocalFree};
    use windows_sys::Win32::Security::Authorization::{
        ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
    };
    use windows_sys::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
    use windows_sys::Win32::Storage::FileSystem::{
        CREATE_NEW, CreateFileW, FILE_ATTRIBUTE_NORMAL, GetVolumeInformationByHandleW,
    };
    // `P`: protected (nothing inherited); SYSTEM, Administrators, OWNER RIGHTS: full control.
    const SDDL: &str = "D:P(A;;FA;;;SY)(A;;FA;;;BA)(A;;FA;;;OW)";
    const FILE_PERSISTENT_ACLS: u32 = 8;
    let wide = |s: &std::ffi::OsStr| s.encode_wide().chain([0]).collect::<Vec<u16>>();
    let sddl = wide(std::ffi::OsStr::new(SDDL));
    // Its `\\?\` form, as std opens files: a path longer than MAX_PATH works too.
    let long = std::path::absolute(path)?
        .to_str()
        .map(|a| std::ffi::OsString::from(verbatim(a)));
    let name = wide(long.as_deref().unwrap_or(path.as_os_str()));
    let mut sd: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
    // SAFETY: a NUL-terminated string in, a descriptor out that is freed below.
    let ok = unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            sddl.as_ptr(),
            SDDL_REVISION_1,
            &mut sd,
            std::ptr::null_mut(),
        )
    };
    if ok == 0 {
        return Err(std::io::Error::last_os_error());
    }
    let sa = SECURITY_ATTRIBUTES {
        nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: sd,
        bInheritHandle: 0,
    };
    // SAFETY: a NUL-terminated path; `sa` and its descriptor live through the call.
    let h = unsafe {
        CreateFileW(
            name.as_ptr(),
            GENERIC_WRITE,
            0,
            &sa,
            CREATE_NEW,
            FILE_ATTRIBUTE_NORMAL,
            std::ptr::null_mut(),
        )
    };
    let err = std::io::Error::last_os_error();
    // SAFETY: the descriptor came from the conversion above; nothing uses it any more.
    unsafe { LocalFree(sd) };
    if h == INVALID_HANDLE_VALUE {
        return Err(err);
    }
    let mut flags = 0u32;
    // SAFETY: a handle just opened; no buffers asked for.
    let read = unsafe {
        GetVolumeInformationByHandleW(
            h,
            std::ptr::null_mut(),
            0,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &mut flags,
            std::ptr::null_mut(),
            0,
        )
    };
    if read != 0 && flags & FILE_PERSISTENT_ACLS == 0 {
        tracing::warn!(
            "{} is on a volume without permissions (FAT or exFAT): saved, but any local user \
             may read it",
            path.display()
        );
    }
    // SAFETY: a valid handle this function owns, handed to the File.
    Ok(unsafe { std::fs::File::from_raw_handle(h as _) })
}

/// Moves a damaged file aside (`<name>.damaged-<unix seconds>`, next to it) so a fresh one can
/// take its place and the old bytes stay for a look; where it went.
pub fn keep_aside(path: &Path) -> std::io::Result<PathBuf> {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or_default();
    let mut to = path.as_os_str().to_owned();
    to.push(format!(".damaged-{secs}"));
    let to = PathBuf::from(to);
    std::fs::rename(path, &to)?;
    Ok(to)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Windows flushes only files open for writing (a finished upload failed there with "Access
    /// is denied"), and nothing in the file changes.
    #[test]
    fn a_file_to_flush_is_open_for_writing_and_stays_as_it_is() {
        let p = std::env::temp_dir().join(format!("vesper-flush-{}", std::process::id()));
        std::fs::write(&p, b"song").unwrap();
        flush_file(&p).unwrap();
        assert_eq!(std::fs::read(&p).unwrap(), b"song");
        open_to_flush(&p).unwrap().write_all(b"S").unwrap();
        assert_eq!(std::fs::read(&p).unwrap(), b"Song");
        std::fs::remove_file(&p).unwrap();
        assert!(flush_file(&p).is_err(), "a missing file isn't made");
    }

    /// Review 4: `create_private` opens the `\\?\` form of a path, as std does, so a data
    /// folder deeper than MAX_PATH works.
    #[test]
    fn long_windows_paths_take_the_verbatim_form() {
        let deep = format!(r"C:\{}\.key.1-2.tmp", "d".repeat(300));
        assert_eq!(verbatim(&deep), format!(r"\\?\{deep}"));
        assert_eq!(verbatim(r"\\nas\share\v\k"), r"\\?\UNC\nas\share\v\k");
        for same in [r"\\?\C:\a", r"\\.\pipe\x", "relative\\a", "/unix/path"] {
            assert_eq!(verbatim(same), same);
        }
    }

    #[test]
    fn writes_replaces_and_keeps_aside() {
        let dir = std::env::temp_dir().join(format!("vesper-core-fs-{}", std::process::id()));
        let p = dir.join("sub").join("site.json");
        write_atomic(&p, b"one").unwrap();
        write_atomic(&p, b"two").unwrap();
        assert_eq!(std::fs::read(&p).unwrap(), b"two");
        let left: Vec<_> = std::fs::read_dir(p.parent().unwrap())
            .unwrap()
            .flatten()
            .map(|e| e.file_name())
            .collect();
        assert_eq!(left.len(), 1, "no temporary file left: {left:?}");
        let aside = keep_aside(&p).unwrap();
        assert!(!p.exists());
        assert_eq!(std::fs::read(&aside).unwrap(), b"two");
        assert!(
            aside
                .file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("site.json.damaged-")
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A secret is never readable by others, not even while it is written (the temporary
    /// file is created `0600`), and a file that was readable before is replaced by a private
    /// one.
    #[cfg(unix)]
    #[test]
    fn a_private_file_is_private_from_the_first_byte() {
        use std::os::unix::fs::PermissionsExt;
        let dir =
            std::env::temp_dir().join(format!("vesper-core-fs-private-{}", std::process::id()));
        let p = dir.join("streaming.json");
        write_atomic(&p, b"old").unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o644)).unwrap();
        write_atomic_private(&p, b"keys").unwrap();
        assert_eq!(std::fs::read(&p).unwrap(), b"keys");
        let mode = std::fs::metadata(&p).unwrap().permissions().mode() & 0o777;
        // (Nothing changes the mode after the write: this is the temporary file's.)
        assert_eq!(mode & 0o077, 0, "{mode:o}");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
