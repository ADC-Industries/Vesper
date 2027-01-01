//! A program's side of the starter ([`crate::starter`]): what it was told, the stop, how the
//! other programs do.
//!
//! The starter's lines are read by a thread of their own, so a program whose work hangs still
//! hears them. When they end, the starter is gone: the program then stops as if told to, and
//! ends for good after [`ALONE`] whatever it is doing, so nothing is left behind.

use crate::local::{Address, Client, Listener};
use crate::starter::address_of;
use crate::talk::{Entry, FromProgram, Hello, ToProgram};
use crate::{ProgramStatus, Role};
use std::io::{BufRead, BufReader, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tokio::sync::watch;

/// How long a program without its starter may take to stop.
pub const ALONE: Duration = Duration::from_secs(5);

/// What a program was started for, and how the others do.
pub struct Duty {
    hello: Hello,
    stop: watch::Receiver<bool>,
    programs: watch::Receiver<Vec<Entry>>,
    /// The starter is gone.
    alone: Arc<AtomicBool>,
    /// It is turned off.
    off: Arc<AtomicBool>,
}

impl Duty {
    /// Takes the starter's words over from standard input (which reads nothing from then on:
    /// what this program starts must not take them). Call it first, once. `log` gets each line
    /// another program logged, when the starter tells this one.
    ///
    /// An error: this process wasn't started by the starter.
    pub fn take_up(log: impl Fn(&str) + Send + 'static) -> std::io::Result<Duty> {
        let mut from = BufReader::new(take_stdin()?);
        let mut first = String::new();
        from.read_line(&mut first)?;
        let Ok(ToProgram::Hello(hello)) = serde_json::from_str(&first) else {
            return Err(std::io::Error::other(
                "this is a part of the Vesper server that only `vesper` itself starts \
                 (run `vesper` without --role)",
            ));
        };
        let (stop_tx, stop) = watch::channel(false);
        let alone = Arc::new(AtomicBool::new(false));
        let gone = alone.clone();
        let off = Arc::new(AtomicBool::new(false));
        let turned_off = off.clone();
        let (programs_tx, programs) = watch::channel(Vec::new());
        std::thread::Builder::new()
            .name("starter".into())
            .spawn(move || {
                let mut line = Vec::new();
                loop {
                    line.clear();
                    match from.read_until(b'\n', &mut line) {
                        Ok(n) if n > 0 => {}
                        Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                        _ => break,
                    }
                    match serde_json::from_slice(&line) {
                        Ok(ToProgram::Programs(p)) => {
                            programs_tx.send_replace(p);
                        }
                        Ok(ToProgram::Log(l)) => log(&l),
                        Ok(ToProgram::Stop) => {
                            stop_tx.send_replace(true);
                        }
                        Ok(ToProgram::Off) => {
                            turned_off.store(true, Ordering::SeqCst);
                            stop_tx.send_replace(true);
                        }
                        Ok(ToProgram::Hello(_)) | Err(_) => {}
                    }
                }
                gone.store(true, Ordering::SeqCst);
                stop_tx.send_replace(true);
                std::thread::sleep(ALONE);
                crate::os::end_now();
            })?;
        Ok(Duty {
            hello,
            stop,
            programs,
            alone,
            off,
        })
    }

    /// The starter's version.
    pub fn version(&self) -> &str {
        &self.hello.version
    }

    /// The zero of all programs' timecodes: the same at every start of this one.
    pub fn epoch(&self) -> std::time::Instant {
        vesper_clock::from_ns(self.hello.epoch)
    }

    /// Resolves once this program is to stop.
    pub async fn stopped(&self) {
        // (An error: the reading thread is gone, and with it the starter.)
        let _ = self.stop.clone().wait_for(|s| *s).await;
    }

    /// The starter is gone: this program stops, but nobody told it to.
    pub fn alone(&self) -> bool {
        self.alone.load(Ordering::SeqCst)
    }

    /// This program stops because it is turned off: there is no next run soon.
    pub fn turned_off(&self) -> bool {
        self.off.load(Ordering::SeqCst)
    }

    /// This program's work is over and it is about to end (also when this is dropped). Without
    /// a starter to see to it, what this program started and left running ends here, and this
    /// program with it.
    pub fn finished(&self) {
        if self.alone() {
            crate::os::end_now();
        }
    }

    /// How all programs do, now and at each change.
    pub fn programs(&self) -> watch::Receiver<Vec<Entry>> {
        self.programs.clone()
    }

    /// Listens where the starter said, for the other programs.
    pub fn listen(&self) -> std::io::Result<Listener> {
        Listener::bind(&self.hello.place, self.hello.key.clone())
    }

    /// The folder for what this program's next run is to find: it goes with the starter.
    pub fn folder(&self) -> &std::path::Path {
        &self.hello.folder
    }

    /// Calling it says that the present run of `role` hangs: the starter ends it and starts it
    /// again.
    pub fn hangs(&self, role: Role) -> impl Fn() + Send + Sync + 'static {
        let programs = self.programs.clone();
        move || {
            let pid = (programs.borrow().iter())
                .find(|e| e.status.role == role)
                .and_then(|e| e.status.pid);
            if let Some(pid) = pid {
                say(&FromProgram::Hangs { role, pid });
            }
        }
    }

    /// Where this program has pictures on the desktop from now on ([`FromProgram::Covers`]).
    pub fn covers(places: Vec<[i32; 4]>) {
        say(&FromProgram::Covers { places });
    }

    /// Control says which programs are turned off ([`FromProgram::Off`]).
    pub fn switch_off(roles: Vec<Role>) {
        say(&FromProgram::Off { roles });
    }

    /// Control has `role` stopped in order and started again ([`FromProgram::Restart`]).
    pub fn restart(role: Role) {
        say(&FromProgram::Restart { role });
    }

    /// The way to the program `role`, wherever it answers at the time.
    pub fn client(&self, role: Role) -> Client {
        let programs = self.programs.clone();
        Client::new(self.hello.key.clone(), move || {
            address_of(&programs.borrow(), role)
        })
    }

    /// Tells the starter that this program does its work, and where the others reach it.
    pub fn ready(&self, address: Option<Address>) {
        say(&FromProgram::Ready { address });
    }
}

fn say(m: &FromProgram) {
    let mut out = std::io::stdout().lock();
    let _ = out.write_all(m.line().as_bytes());
    let _ = out.flush();
}

impl Drop for Duty {
    fn drop(&mut self) {
        self.finished();
    }
}

/// The present statuses without the addresses, as the server's API gives them.
pub fn statuses(entries: &[Entry]) -> Vec<ProgramStatus> {
    entries.iter().map(|e| e.status.clone()).collect()
}

/// Standard input as a file of this process's own, not passed on to what it starts; in its
/// place, one that is at its end.
#[cfg(unix)]
fn take_stdin() -> std::io::Result<std::fs::File> {
    use std::os::fd::{AsFd, AsRawFd};
    // (`try_clone_to_owned`: closed in what this process starts.)
    let own = std::io::stdin().as_fd().try_clone_to_owned()?;
    let none = std::fs::File::open("/dev/null")?;
    // SAFETY: both are open file descriptors; 0 is replaced in one step.
    if unsafe { libc::dup2(none.as_raw_fd(), 0) } < 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(own.into())
}

#[cfg(windows)]
fn take_stdin() -> std::io::Result<std::fs::File> {
    use std::os::windows::io::{AsHandle, IntoRawHandle};
    use windows_sys::Win32::System::Console::{STD_INPUT_HANDLE, SetStdHandle};
    // (`try_clone_to_owned`: not inherited by what this process starts.)
    let own = std::io::stdin().as_handle().try_clone_to_owned()?;
    let none = std::fs::File::open("NUL")?.into_raw_handle();
    // SAFETY: an open handle, never closed from here on.
    if unsafe { SetStdHandle(STD_INPUT_HANDLE, none.cast()) } == 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(own.into())
}
