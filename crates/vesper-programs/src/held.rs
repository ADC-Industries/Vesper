//! Open files the starter holds for a program, for its next run ([`Held`], Unix): the display
//! gives it each graphics device it drives. The kernel keeps what such a file shows for as long
//! as somebody has it open, so a projector goes on showing the last picture while the display
//! is started again; the new run takes the file back ([`Holder`]) and goes on from there.
//!
//! One Unix socket in the starter's folder, which is open to this account only. A request is a
//! line, `hold NAME` (the file comes with it), `take NAME` or `drop NAME`; the answer is a byte,
//! with the file if there is one.

use crate::lock;
use std::collections::HashMap;
use std::io::{Error, ErrorKind, Result};
use std::os::fd::{AsRawFd, BorrowedFd, FromRawFd, OwnedFd};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// The socket's name in the starter's folder.
const SOCKET: &str = "held.sock";
/// The longest request.
const LONGEST: usize = 512;
/// Nobody waits longer for the other end.
const LIMIT: Duration = Duration::from_secs(2);

/// The starter's side: the files, for as long as it lives.
#[derive(Clone, Default)]
pub struct Held(Arc<Mutex<HashMap<String, OwnedFd>>>);

impl Held {
    /// Answers in `folder` on a thread of its own.
    pub fn serve(folder: &Path) -> Result<Held> {
        let held = Held::default();
        let l = UnixListener::bind(folder.join(SOCKET))?;
        let h = held.clone();
        std::thread::Builder::new()
            .name("held".into())
            .spawn(move || {
                for s in l.incoming().flatten() {
                    // (One that asks nonsense gets no answer.)
                    let _ = h.answer(&s);
                }
            })?;
        Ok(held)
    }

    /// Lets go of them all: what they showed goes off.
    pub fn clear(&self) {
        lock(&self.0).clear();
    }

    fn answer(&self, s: &UnixStream) -> Result<()> {
        s.set_read_timeout(Some(LIMIT))?;
        s.set_write_timeout(Some(LIMIT))?;
        let (line, file) = receive(s)?;
        let line = String::from_utf8(line).map_err(Error::other)?;
        let (what, name) = line.split_once(' ').ok_or(ErrorKind::InvalidData)?;
        let mut held = lock(&self.0);
        match (what, file) {
            ("hold", Some(f)) => {
                held.insert(name.to_owned(), f);
                drop(held);
                send(s, b"+", None)
            }
            // (It stays held: that run may crash too.)
            ("take", None) => {
                use std::os::fd::AsFd;
                let f = held.get(name).map(|f| f.try_clone()).transpose()?;
                drop(held);
                send(s, b"+", f.as_ref().map(|f| f.as_fd()))
            }
            ("drop", None) => {
                held.remove(name);
                drop(held);
                send(s, b"+", None)
            }
            _ => Err(ErrorKind::InvalidData.into()),
        }
    }
}

/// A program's side.
#[derive(Clone, Debug)]
pub struct Holder(PathBuf);

impl Holder {
    /// The one that answers in the starter's `folder`.
    pub fn in_folder(folder: &Path) -> Holder {
        Holder(folder.join(SOCKET))
    }

    fn ask(&self, line: &str, file: Option<BorrowedFd<'_>>) -> Result<Option<OwnedFd>> {
        let s = UnixStream::connect(&self.0)?;
        s.set_read_timeout(Some(LIMIT))?;
        s.set_write_timeout(Some(LIMIT))?;
        send(&s, line.as_bytes(), file)?;
        let (answer, file) = receive(&s)?;
        match answer.as_slice() {
            b"+" => Ok(file),
            _ => Err(ErrorKind::UnexpectedEof.into()),
        }
    }

    /// Has `file` held as `name`, in place of the one before.
    pub fn hold(&self, name: &str, file: BorrowedFd<'_>) -> Result<()> {
        self.ask(&format!("hold {name}"), Some(file)).map(|_| ())
    }

    /// The file held as `name`.
    pub fn take(&self, name: &str) -> Result<Option<OwnedFd>> {
        self.ask(&format!("take {name}"), None)
    }

    /// It needn't be held any more.
    pub fn let_go(&self, name: &str) -> Result<()> {
        self.ask(&format!("drop {name}"), None).map(|_| ())
    }
}

/// Room for one file in a message's extra part.
#[repr(align(8))]
struct Extra([u8; 64]);

fn send(s: &UnixStream, bytes: &[u8], file: Option<BorrowedFd<'_>>) -> Result<()> {
    let mut part = libc::iovec {
        iov_base: bytes.as_ptr().cast_mut().cast(),
        iov_len: bytes.len(),
    };
    let mut extra = Extra([0; 64]);
    // SAFETY: plain data, zero is each field's "none".
    let mut m: libc::msghdr = unsafe { std::mem::zeroed() };
    m.msg_iov = &raw mut part;
    m.msg_iovlen = 1;
    if let Some(f) = file {
        let size = size_of::<libc::c_int>() as u32;
        m.msg_control = extra.0.as_mut_ptr().cast();
        // SAFETY: only sums; `extra` is aligned for a header and has room for one with a file.
        unsafe {
            m.msg_controllen = libc::CMSG_SPACE(size) as _;
            let c = libc::CMSG_FIRSTHDR(&raw const m);
            (*c).cmsg_level = libc::SOL_SOCKET;
            (*c).cmsg_type = libc::SCM_RIGHTS;
            (*c).cmsg_len = libc::CMSG_LEN(size) as _;
            libc::CMSG_DATA(c)
                .cast::<libc::c_int>()
                .write_unaligned(f.as_raw_fd());
        }
    }
    // SAFETY: `m` points at `part` and `extra`, which live until it returns.
    match unsafe { libc::sendmsg(s.as_raw_fd(), &raw const m, libc::MSG_NOSIGNAL) } {
        n if n == bytes.len() as isize => Ok(()),
        n if n >= 0 => Err(ErrorKind::WriteZero.into()),
        _ => Err(Error::last_os_error()),
    }
}

/// (A request is one short message: it comes whole.)
fn receive(s: &UnixStream) -> Result<(Vec<u8>, Option<OwnedFd>)> {
    let mut bytes = vec![0u8; LONGEST];
    let mut part = libc::iovec {
        iov_base: bytes.as_mut_ptr().cast(),
        iov_len: bytes.len(),
    };
    let mut extra = Extra([0; 64]);
    // SAFETY: plain data, zero is each field's "none".
    let mut m: libc::msghdr = unsafe { std::mem::zeroed() };
    m.msg_iov = &raw mut part;
    m.msg_iovlen = 1;
    m.msg_control = extra.0.as_mut_ptr().cast();
    m.msg_controllen = extra.0.len() as _;
    // SAFETY: `m` points at `bytes` and `extra` with their sizes.
    let n = unsafe { libc::recvmsg(s.as_raw_fd(), &raw mut m, libc::MSG_CMSG_CLOEXEC) };
    if n < 0 {
        return Err(Error::last_os_error());
    }
    let mut file = None;
    // SAFETY: the kernel filled `m`; each header and its data lie in `extra`, and every file in
    // them is new and nobody else's.
    unsafe {
        let mut c = libc::CMSG_FIRSTHDR(&raw const m);
        while !c.is_null() {
            if (*c).cmsg_level == libc::SOL_SOCKET && (*c).cmsg_type == libc::SCM_RIGHTS {
                let of = (*c).cmsg_len as usize - libc::CMSG_LEN(0) as usize;
                for i in 0..of / size_of::<libc::c_int>() {
                    let fd = libc::CMSG_DATA(c)
                        .cast::<libc::c_int>()
                        .add(i)
                        .read_unaligned();
                    file = Some(OwnedFd::from_raw_fd(fd));
                }
            }
            c = libc::CMSG_NXTHDR(&raw const m, c);
        }
    }
    bytes.truncate(n as usize);
    Ok((bytes, file))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Seek, SeekFrom, Write};
    use std::os::fd::AsFd;

    #[test]
    fn a_held_file_is_the_same_open_file_for_the_next_run() {
        let dir = tempfile::tempdir().unwrap();
        let _held = Held::serve(dir.path()).unwrap();
        let h = Holder::in_folder(dir.path());
        assert!(h.take("card").unwrap().is_none());
        let mut f = tempfile::tempfile().unwrap();
        f.write_all(b"last picture").unwrap();
        f.seek(SeekFrom::Start(5)).unwrap();
        h.hold("card", f.as_fd()).unwrap();
        drop(f);
        for _ in 0..2 {
            let mut f = std::fs::File::from(h.take("card").unwrap().expect("held"));
            let mut s = String::new();
            // (The place in it too: it isn't opened anew.)
            assert_eq!(f.stream_position().unwrap(), 5);
            f.read_to_string(&mut s).unwrap();
            assert_eq!(s, "picture");
            f.seek(SeekFrom::Start(5)).unwrap();
        }
        assert!(h.take("other").unwrap().is_none());
        h.let_go("card").unwrap();
        assert!(h.take("card").unwrap().is_none());
    }

    #[test]
    fn nonsense_gets_no_answer_and_harms_nobody() {
        let dir = tempfile::tempdir().unwrap();
        let _held = Held::serve(dir.path()).unwrap();
        let h = Holder::in_folder(dir.path());
        for line in ["", "hold card", "what card", "\u{0}"] {
            assert!(h.ask(line, None).is_err(), "{line:?}");
        }
        assert!(h.take("card").unwrap().is_none());
    }
}
