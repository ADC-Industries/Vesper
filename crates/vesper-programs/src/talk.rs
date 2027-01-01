//! What the starter and a program tell each other: JSON, a line each. The starter writes to the
//! program's standard input, the program to its standard output. Standard input rather than the
//! command line or the environment, which other accounts can read: the first line has the key.

use crate::local::Address;
use protocol::ProgramStatus;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// What every request on the private connection carries, made at each start of the starter.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Key(String);

impl Key {
    /// A new one: 256 random bits.
    pub fn random() -> Key {
        Key(format!(
            "{}{}",
            uuid::Uuid::new_v4().simple(),
            uuid::Uuid::new_v4().simple()
        ))
    }

    pub(crate) fn as_str(&self) -> &str {
        &self.0
    }

    /// Whether `given` is it, in the same time whatever it is.
    pub(crate) fn is(&self, given: &[u8]) -> bool {
        let own = self.0.as_bytes();
        own.len() == given.len() && own.iter().zip(given).fold(0, |d, (a, b)| d | (a ^ b)) == 0
    }
}

impl std::fmt::Debug for Key {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Key(…)")
    }
}

/// Where a program is to listen for the others.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Place {
    /// A Unix socket at this path.
    Unix(PathBuf),
    /// Any free port on 127.0.0.1.
    Loopback,
}

/// The starter's first line to a program.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Hello {
    pub key: Key,
    pub place: Place,
    /// The starter's version: all programs come from one binary.
    pub version: String,
    /// The zero of every program's timecodes ([`vesper_clock`] value): the starter's start, so
    /// a program started again numbers its frames and sound as before.
    pub epoch: u64,
    /// This account's own folder for what outlives a program but not the starter. A file of a
    /// program's own there is named `<role>-…`: it goes when the program is turned off.
    pub folder: PathBuf,
}

/// One program as the others see it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub status: ProgramStatus,
    /// Where it answers, while it runs and is ready.
    pub address: Option<Address>,
}

/// A line from the starter.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ToProgram {
    Hello(Hello),
    /// Every program's state, again at each change.
    Programs(Vec<Entry>),
    /// A line another program logged.
    Log(String),
    /// Finish and end.
    Stop,
    /// The same, and it isn't started again until somebody turns it on: nothing of it is to be
    /// left for a next run.
    Off,
}

/// A line from a program.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FromProgram {
    /// It does its work; the others reach it at `address`.
    Ready { address: Option<Address> },
    /// Run `pid` of `role` doesn't answer any more though it runs: end it, to be started again.
    Hangs { role: crate::Role, pid: u32 },
    /// It has pictures on the desktop at these places now (x, y, width, height in pixels):
    /// should it crash, black windows are put there until its next run has them again.
    Covers { places: Vec<[i32; 4]> },
    /// Control's word: these programs are turned off, and no others. One that runs is stopped
    /// in order; one that was turned off and isn't in it any more is started.
    Off { roles: Vec<crate::Role> },
    /// Control's word: stop `role` in order and start it again (nothing for one that is off).
    Restart { role: crate::Role },
}

/// Before a [`FromProgram`]: any other line on a program's standard output (a library's
/// `print`) is a line of its log.
const MARK: &str = "\u{1}vesper-program ";

impl FromProgram {
    /// As written, on a line of its own whatever was printed before it.
    pub fn line(&self) -> String {
        let json = serde_json::to_string(self).expect("plain data");
        format!("\n{MARK}{json}\n")
    }

    /// The message in `line`, when it is one.
    pub fn read(line: &str) -> Option<FromProgram> {
        serde_json::from_str(line.strip_prefix(MARK)?).ok()
    }
}

/// The folder of the programs' sockets and of what one keeps for its next run, open to this
/// account only, removed with this. (On Windows the programs listen on loopback.)
pub struct SocketFolder {
    path: PathBuf,
}

impl SocketFolder {
    /// A new one of this process's own, in the service's runtime folder (`RUNTIME_DIRECTORY`,
    /// systemd's), else in the user's, else among the temporary files.
    #[cfg(unix)]
    pub fn make() -> std::io::Result<SocketFolder> {
        use std::os::unix::fs::DirBuilderExt;
        let name = format!(
            "vesper-{}-{}",
            std::process::id(),
            &Key::random().as_str()[..8]
        );
        let mut last = None;
        // (A socket's path has room for about 100 characters.)
        for base in [
            std::env::var_os("RUNTIME_DIRECTORY").and_then(|v| std::env::split_paths(&v).next()),
            std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from),
            Some(std::env::temp_dir()),
            Some(PathBuf::from("/tmp")),
        ]
        .into_iter()
        .flatten()
        .filter(|b| b.is_absolute() && b.as_os_str().len() < 60)
        {
            let path = base.join(&name);
            // Refused when it is there already: nobody else's folder is ever taken.
            match std::fs::DirBuilder::new().mode(0o700).create(&path) {
                Ok(()) => return Ok(SocketFolder { path }),
                Err(e) => last = Some(e),
            }
        }
        Err(last.unwrap_or_else(|| std::io::Error::other("no folder for the programs' sockets")))
    }

    #[cfg(not(unix))]
    pub fn make() -> std::io::Result<SocketFolder> {
        // (A user's temporary files are that user's own.)
        let path = std::env::temp_dir().join(format!(
            "vesper-{}-{}",
            std::process::id(),
            &Key::random().as_str()[..8]
        ));
        std::fs::create_dir(&path)?;
        Ok(SocketFolder { path })
    }

    pub fn path(&self) -> &std::path::Path {
        &self.path
    }

    /// Where the program called `name` listens.
    pub fn place(&self, name: &str) -> Place {
        if cfg!(unix) {
            Place::Unix(self.path.join(format!("{name}.sock")))
        } else {
            Place::Loopback
        }
    }
}

impl Drop for SocketFolder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_is_told_from_what_a_library_prints() {
        let m = FromProgram::Ready { address: None };
        let line = m.line();
        assert_eq!(FromProgram::read(line.trim_matches('\n')), Some(m));
        assert_eq!(FromProgram::read(r#"{"ready":{"address":null}}"#), None);
        assert_eq!(FromProgram::read("hello"), None);
    }

    #[test]
    fn the_key_is_compared_whole_and_never_shown() {
        let k = Key::random();
        assert_eq!(k.as_str().len(), 64);
        assert_ne!(k, Key::random());
        assert!(k.is(k.as_str().as_bytes()));
        assert!(!k.is(b""));
        assert!(!k.is(&k.as_str().as_bytes()[1..]));
        assert_eq!(format!("{k:?}"), "Key(…)");
    }
}
