//! Disk space for the Codex's media (Linux and Windows).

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
    fn the_files_below_a_folder_are_counted() {
        let d = std::env::temp_dir().join(format!("codex-usage-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(d.join("in")).unwrap();
        std::fs::write(d.join("in/b"), b"abc").unwrap();
        assert_eq!(dir_usage(&d), (3, 1));
        std::fs::remove_dir_all(&d).ok();
    }
}
