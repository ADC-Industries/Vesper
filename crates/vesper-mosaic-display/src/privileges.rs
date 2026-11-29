//! `join` and `leave` run as root (sudo) on Linux: they become the state folder's owner (the
//! service's user, `vesper-mosaic-display`) with its groups (`idn` for the machine's Node
//! endpoint) before anything else, so a Node they host writes its state as that user and
//! never leaves root's files in the service's folder (R10 B1-1). Root stays root only when
//! the folder is root's own or doesn't exist (a box set up by hand).

use crate::node::Failure;
use std::path::Path;

/// The user to become: the owner of the state folder (`folder_owner`), when running as root
/// (`euid` 0) and that owner isn't root. `None`: stay as is.
pub fn user_to_become(euid: u32, folder_owner: Option<u32>) -> Option<u32> {
    (euid == 0).then_some(folder_owner?).filter(|&uid| uid != 0)
}

/// Becomes the owner of `state_dir` when running as root ([`user_to_become`]): its groups
/// (initgroups), its group, then its user, for good. The user's name when it did; `Ok(None)`
/// when nothing needed doing.
#[cfg(target_os = "linux")]
pub fn become_state_owner(state_dir: &Path) -> Result<Option<String>, Failure> {
    use crate::node::exit;
    use std::ffi::{CStr, CString};
    use std::os::unix::fs::MetadataExt;

    // SAFETY: geteuid has no preconditions.
    let euid = unsafe { libc::geteuid() };
    let owner = std::fs::metadata(state_dir).ok().map(|m| m.uid());
    let Some(uid) = user_to_become(euid, owner) else {
        return Ok(None);
    };
    let failed = |what: String| {
        Failure::new(
            exit::FAILED,
            format!(
                "{what}: run this as the owner of {} instead (sudo -u vesper-mosaic-display \
                 vesper-mosaic-display …)",
                state_dir.display()
            ),
        )
    };
    // The owner's passwd entry: its name (for its groups) and its group.
    let mut pw: libc::passwd = unsafe { std::mem::zeroed() };
    let mut buf = vec![0 as libc::c_char; 16 * 1024];
    let mut found: *mut libc::passwd = std::ptr::null_mut();
    // SAFETY: pw, buf and found outlive the call; buf's length is passed.
    let r = unsafe { libc::getpwuid_r(uid, &mut pw, buf.as_mut_ptr(), buf.len(), &mut found) };
    if r != 0 || found.is_null() {
        return Err(failed(format!(
            "no user with ID {uid} (the state folder's owner)"
        )));
    }
    // SAFETY: getpwuid_r succeeded: pw_name points into buf, NUL-terminated.
    let name: CString = unsafe { CStr::from_ptr(pw.pw_name) }.to_owned();
    let gid = pw.pw_gid;
    let os = |what: &str| failed(format!("{what}: {}", std::io::Error::last_os_error()));
    // SAFETY: plain system calls with valid arguments; name is NUL-terminated.
    unsafe {
        if libc::initgroups(name.as_ptr(), gid) != 0 {
            return Err(os("initgroups"));
        }
        if libc::setgid(gid) != 0 {
            return Err(os("setgid"));
        }
        if libc::setuid(uid) != 0 {
            return Err(os("setuid"));
        }
        // For good: root can't come back.
        if libc::geteuid() != uid || libc::getuid() != uid || libc::setuid(0) == 0 {
            return Err(failed("couldn't leave root for good".into()));
        }
    }
    // The service's home (as its unit sets it), not root's.
    // SAFETY: called from main before any other thread starts.
    unsafe { std::env::set_var("HOME", state_dir) };
    let name = name.to_string_lossy().into_owned();
    tracing::debug!("running as {name} (the state folder's owner)");
    Ok(Some(name))
}

/// Elsewhere: nothing to do.
#[cfg(not(target_os = "linux"))]
pub fn become_state_owner(_state_dir: &Path) -> Result<Option<String>, Failure> {
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn root_becomes_the_folders_owner_unless_it_is_roots() {
        assert_eq!(user_to_become(0, Some(998)), Some(998));
        assert_eq!(user_to_become(0, Some(0)), None, "root's own folder");
        assert_eq!(user_to_become(0, None), None, "no folder");
        assert_eq!(user_to_become(1000, Some(998)), None, "not root");
    }

    /// Not root (the tests' case): nothing changes.
    #[test]
    fn a_user_stays_as_it_is() {
        if unsafe_euid() != 0 {
            assert_eq!(become_state_owner(&std::env::temp_dir()), Ok(None));
        }
    }

    fn unsafe_euid() -> u32 {
        #[cfg(target_os = "linux")]
        {
            // SAFETY: no preconditions.
            unsafe { libc::geteuid() }
        }
        #[cfg(not(target_os = "linux"))]
        {
            1
        }
    }
}
