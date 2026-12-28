//! What differs between the systems: a program and everything it started, ended together, and
//! how an end is said in words.

use std::process::{Child, Command, ExitStatus};

#[cfg(unix)]
pub use unix::*;
#[cfg(windows)]
pub use windows::*;

#[cfg(unix)]
mod unix {
    use super::*;
    use std::os::unix::process::{CommandExt, ExitStatusExt};
    use std::sync::Mutex;

    /// A process group of its own: Ctrl-C in a terminal reaches the starter only, which stops
    /// the programs in order; and what a program started can be ended with it.
    pub fn prepare(cmd: &mut Command, name: &str) {
        cmd.process_group(0);
        // (Started through /proc/self/exe: its own name in `ps`.)
        cmd.arg0(name);
    }

    /// A program and what it started.
    pub struct Family {
        /// The group's leader, the program, until it is reaped: its number can't be another
        /// process's before.
        leader: Mutex<Option<i32>>,
    }

    impl Family {
        pub fn of(child: &Child) -> std::io::Result<Family> {
            Ok(Family {
                leader: Mutex::new(Some(child.id() as i32)),
            })
        }

        /// Ends them all now.
        pub fn kill(&self) {
            if let Some(p) = *crate::lock(&self.leader) {
                // SAFETY: a plain system call; the group's leader isn't reaped, so the number
                // is still this group's.
                unsafe { libc::killpg(p, libc::SIGKILL) };
            }
        }

        /// Waits for the program's end, then ends what it left running (a decoder, a plugin
        /// host): the program started again must not meet them.
        pub fn wait(&self, child: &mut Child) -> std::io::Result<ExitStatus> {
            loop {
                let mut info = std::mem::MaybeUninit::<libc::siginfo_t>::zeroed();
                // SAFETY: `info` is a valid place for the answer. WNOWAIT leaves the process
                // to be reaped below.
                let r = unsafe {
                    libc::waitid(
                        libc::P_PID,
                        child.id(),
                        info.as_mut_ptr(),
                        libc::WEXITED | libc::WNOWAIT,
                    )
                };
                if r == 0 {
                    break;
                }
                // (It can't fail for a child of ours; if it did, `wait` below says why.)
                if std::io::Error::last_os_error().kind() != std::io::ErrorKind::Interrupted {
                    break;
                }
            }
            self.kill();
            let st = child.wait();
            *crate::lock(&self.leader) = None;
            st
        }
    }

    /// How it ended, in words.
    pub fn why(st: ExitStatus) -> String {
        if let Some(c) = st.code() {
            return format!("ended with exit code {c}");
        }
        let sig = st.signal().unwrap_or(0);
        let name = match sig {
            libc::SIGKILL => " (killed)",
            libc::SIGSEGV => " (a memory fault)",
            libc::SIGBUS => " (a memory fault)",
            libc::SIGABRT => " (it aborted)",
            libc::SIGILL => " (an illegal instruction)",
            libc::SIGFPE => " (an arithmetic fault)",
            libc::SIGTERM => " (told to end)",
            _ => "",
        };
        format!("ended by signal {sig}{name}")
    }

    /// (The service's control group ends what a killed starter leaves; elsewhere each program
    /// ends itself when its starter is gone, [`crate::duty`].)
    pub fn tie_to_this_process() -> std::io::Result<()> {
        Ok(())
    }

    /// Ends this process and what it started, with nothing run any more: what hangs may hang
    /// in a destructor.
    pub fn end_now() -> ! {
        // SAFETY: plain system calls. The group is this program's own ([`prepare`]) when this
        // process leads it.
        unsafe {
            if libc::getpgrp() == libc::getpid() {
                libc::kill(0, libc::SIGKILL);
            }
            libc::_exit(1)
        }
    }
}

#[cfg(windows)]
mod windows {
    use super::*;
    use std::os::windows::io::{AsHandle, AsRawHandle, OwnedHandle};
    use std::os::windows::process::CommandExt;
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
        SetInformationJobObject, TerminateJobObject,
    };
    use windows_sys::Win32::System::Threading::{
        CREATE_NO_WINDOW, GetCurrentProcess, TerminateProcess,
    };

    /// No console window of its own (and so no Ctrl-C from the starter's console: the starter
    /// stops the programs in order).
    pub fn prepare(cmd: &mut Command, _name: &str) {
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    /// A job object whose processes end when its last handle closes.
    struct Job(HANDLE);
    // SAFETY: a job's handle may be used from any thread.
    unsafe impl Send for Job {}
    // SAFETY: as above.
    unsafe impl Sync for Job {}

    impl Job {
        fn new() -> std::io::Result<Job> {
            // SAFETY: no name and no attributes (the handle isn't inherited): both null.
            let h = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
            if h.is_null() {
                return Err(std::io::Error::last_os_error());
            }
            let job = Job(h);
            // SAFETY: plain data, zero is each field's "not set".
            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            // SAFETY: `info` is what this class of information is, with its size.
            let ok = unsafe {
                SetInformationJobObject(
                    job.0,
                    JobObjectExtendedLimitInformation,
                    (&raw const info).cast(),
                    size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                )
            };
            if ok == 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(job)
        }

        fn take(&self, process: HANDLE) -> std::io::Result<()> {
            // SAFETY: both handles are open.
            if unsafe { AssignProcessToJobObject(self.0, process) } == 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        }
    }

    impl Drop for Job {
        fn drop(&mut self) {
            // SAFETY: the handle is this job's own.
            unsafe { CloseHandle(self.0) };
        }
    }

    /// A program and what it started.
    pub struct Family {
        /// (`None`: Windows refused one; the program alone is ended then.)
        job: Option<Job>,
        program: OwnedHandle,
    }

    impl Family {
        pub fn of(child: &Child) -> std::io::Result<Family> {
            let program = child.as_handle().try_clone_to_owned()?;
            let job = Job::new().and_then(|j| {
                j.take(program.as_raw_handle() as HANDLE)?;
                Ok(j)
            });
            Ok(Family {
                job: job.ok(),
                program,
            })
        }

        /// Ends them all now.
        pub fn kill(&self) {
            // SAFETY: both handles are open.
            unsafe {
                match &self.job {
                    Some(j) => TerminateJobObject(j.0, 1),
                    None => TerminateProcess(self.program.as_raw_handle() as HANDLE, 1),
                }
            };
        }

        /// Waits for the program's end, then ends what it left running.
        pub fn wait(&self, child: &mut Child) -> std::io::Result<ExitStatus> {
            let st = child.wait();
            self.kill();
            st
        }
    }

    /// How it ended, in words.
    pub fn why(st: ExitStatus) -> String {
        let c = st.code().unwrap_or(0) as u32;
        let what = match c {
            0xC000_0005 => " (a memory fault)",
            0xC000_00FD => " (its stack ran out)",
            0xC000_0409 => " (it aborted)",
            0xC000_013A => " (its console closed)",
            _ => "",
        };
        if c > 0xFFFF {
            format!("ended with code 0x{c:08X}{what}")
        } else {
            format!("ended with exit code {c}")
        }
    }

    /// This process and all it starts in one job that ends with this process, however it ends.
    pub fn tie_to_this_process() -> std::io::Result<()> {
        let job = Job::new()?;
        // SAFETY: the current process's pseudo handle.
        job.take(unsafe { GetCurrentProcess() })?;
        // Open until the process is gone: closing it would end this process too.
        std::mem::forget(job);
        Ok(())
    }

    /// Ends this process with nothing run any more: what hangs may hang in a destructor.
    pub fn end_now() -> ! {
        // SAFETY: the current process's pseudo handle.
        unsafe { TerminateProcess(GetCurrentProcess(), 1) };
        std::process::abort()
    }
}
