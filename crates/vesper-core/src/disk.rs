//! How much room a disk has (Linux and Windows).

use std::path::Path;

/// A filesystem's size and the space this process may still use on it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DiskSpace {
    /// Bytes on the filesystem.
    pub total: u64,
    /// Bytes this process can still write (without reserved blocks).
    pub available: u64,
}

impl DiskSpace {
    /// What the Codex keeps free: 5 % of the disk plus 2 GiB (`percent`, `bytes` from
    /// its options).
    pub fn reserve(&self, percent: f64, bytes: u64) -> u64 {
        ((self.total as f64) * percent / 100.0) as u64 + bytes
    }
}

/// The filesystem holding `path` (an existing file or folder).
#[cfg(unix)]
pub fn space(path: &Path) -> std::io::Result<DiskSpace> {
    use std::os::unix::ffi::OsStrExt;
    let c = std::ffi::CString::new(path.as_os_str().as_bytes())
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidInput, e))?;
    let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: `c` is a valid NUL-terminated path and `s` a writable statvfs.
    if unsafe { libc::statvfs(c.as_ptr(), &mut s) } != 0 {
        return Err(std::io::Error::last_os_error());
    }
    let unit = s.f_frsize as u64;
    Ok(DiskSpace {
        total: (s.f_blocks as u64).saturating_mul(unit),
        available: (s.f_bavail as u64).saturating_mul(unit),
    })
}

/// The filesystem holding `path` (an existing file or folder).
#[cfg(windows)]
pub fn space(path: &Path) -> std::io::Result<DiskSpace> {
    use std::os::windows::ffi::OsStrExt;
    let wide: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let (mut available, mut total, mut free) = (0u64, 0u64, 0u64);
    // SAFETY: `wide` is NUL-terminated; the three outputs are valid u64s.
    let ok = unsafe {
        windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(
            wide.as_ptr(),
            &mut available,
            &mut total,
            &mut free,
        )
    };
    if ok == 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(DiskSpace { total, available })
}
