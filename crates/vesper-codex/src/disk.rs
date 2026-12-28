//! Disk space and file moves for the Codex's media (Linux and Windows).

use std::path::Path;

pub use vesper_core::disk::{DiskSpace, space};

/// Lowers the calling thread's CPU priority (media probing and thumbnails, which must not
/// disturb the outputs' frame pacing). On Linux threads it starts afterwards inherit it; on
/// Windows they don't (a new thread starts at normal priority): lower each thread there.
pub fn lower_thread_priority() {
    #[cfg(target_os = "linux")]
    // SAFETY: plain syscalls on the calling thread.
    unsafe {
        let tid = libc::gettid();
        if libc::setpriority(libc::PRIO_PROCESS, tid as libc::id_t, 19) != 0 {
            tracing::debug!(
                "lowering a media worker's priority: {}",
                std::io::Error::last_os_error()
            );
        }
    }
    #[cfg(windows)]
    // SAFETY: the pseudo handle of the calling thread.
    unsafe {
        use windows_sys::Win32::System::Threading::{
            GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_LOWEST,
        };
        SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_LOWEST);
    }
}

/// Moves a file: a rename, or (onto another filesystem) a copy to a temporary file next to
/// `to`, synced and renamed into place, then the source removed.
pub fn move_file(from: &Path, to: &Path) -> std::io::Result<()> {
    match std::fs::rename(from, to) {
        Ok(()) => return Ok(()),
        Err(e) if e.kind() != std::io::ErrorKind::CrossesDevices => return Err(e),
        Err(_) => {}
    }
    let dir = to.parent().unwrap_or(Path::new("."));
    let tmp = dir.join(format!(
        ".{}.{}.tmp",
        to.file_name().and_then(|n| n.to_str()).unwrap_or("file"),
        uuid::Uuid::new_v4().simple()
    ));
    let copied = (|| {
        std::fs::copy(from, &tmp)?;
        std::fs::File::open(&tmp)?.sync_all()?;
        std::fs::rename(&tmp, to)
    })();
    if let Err(e) = copied {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    std::fs::remove_file(from)
}

/// Bytes and number of the files below `dir` (recursively).
pub fn dir_usage(dir: &Path) -> (u64, u64) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return (0, 0);
    };
    let mut out = (0, 0);
    for e in rd.flatten() {
        let Ok(t) = e.file_type() else { continue };
        if t.is_dir() {
            let (b, n) = dir_usage(&e.path());
            out.0 += b;
            out.1 += n;
        } else if let Ok(m) = e.metadata() {
            out.0 += m.len();
            out.1 += 1;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn space_of_the_temp_dir() {
        let s = space(&std::env::temp_dir()).unwrap();
        assert!(s.total > 0 && s.available <= s.total, "{s:?}");
        let r = DiskSpace {
            total: 100 << 30,
            available: 0,
        }
        .reserve(5.0, 2 << 30);
        assert_eq!(r, (5 << 30) + (2 << 30));
    }

    #[test]
    fn move_file_renames() {
        let d = std::env::temp_dir().join(format!("codex-move-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("a"), b"abc").unwrap();
        move_file(&d.join("a"), &d.join("b")).unwrap();
        assert!(!d.join("a").exists());
        assert_eq!(std::fs::read(d.join("b")).unwrap(), b"abc");
        assert_eq!(dir_usage(&d), (3, 1));
        std::fs::remove_dir_all(&d).ok();
    }
}
