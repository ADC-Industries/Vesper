//! IDN's helpers as calls in a Vesper program's own executable (IDN's `docs/HOSTING.md` §6,
//! "Helpers in your own executable", since IDN v0.4.37-Beta72).
//!
//! Some of IDN's parts start a helper of IDN's and talk to it: the mixing desk its plugin host
//! (`idn-plugin-host`: a plugin that crashes takes only that process down, and the desk plays
//! that sound dry and starts the host again). Rather than ship each helper as a program of its
//! own, the Vesper program carries it: [`run_if_asked`] tells IDN that every helper is this
//! program (`idn_common::paths::set_helper_program`: a helper `NAME` is started as
//! `PROGRAM --idn-helper NAME ARGS…`) and, when this process was started so, runs that
//! helper's call and returns its exit code. A helper is always a process of its own: `main`
//! returns that code at once, before anything else of the program (no log, no settings, no GPU,
//! no lock), so a helper's process stays light.
//!
//! **Which helpers a program carries** ([`carried`]): the ones something in it starts. The
//! server carries the plugin host (feature `plugin-host`); Vesper Mosaic Display and the
//! Launcher start no helper and don't call this. Not carried anywhere: IDN's `idn` and
//! `idn-node` programs, the session agent (`idn-session`) and the Node's service programs
//! (`idn-switcher`, `idn-display`, `idn-aoip`): the Nodes Vesper hosts run no IDN module (none
//! turned on by Vesper) and are no machine service, so nothing starts them. Started with one of
//! those names, or any other, the process says so on stderr and exits [`UNKNOWN_EXIT`].
//!
//! `idn-codec` (and FFmpeg's `ffmpeg` and `ffprobe`) stay programs of their own in IDN's
//! programs folder ([`crate::programs`]). The captions worker is no helper by name: the server
//! serves it before this (`idn_captions::worker::serve_if_asked`, the very first call of `main`).

use std::process::ExitCode;

/// The argument before a helper's name: `PROGRAM --idn-helper NAME ARGS…`.
pub const FLAG: &str = "--idn-helper";

/// The exit code of a process started as a helper this program doesn't carry (or with no
/// name), as IDN's own example host has it.
pub const UNKNOWN_EXIT: u8 = 2;

/// The helpers this program carries, by IDN's names.
pub fn carried() -> &'static [&'static str] {
    CARRIED
}

#[cfg(feature = "plugin-host")]
const CARRIED: &[&str] = &["idn-plugin-host"];
#[cfg(not(feature = "plugin-host"))]
const CARRIED: &[&str] = &[];

/// The first thing of `main` (after the captions worker): every IDN helper this process
/// starts from now on is this program, and when this process was started as a helper
/// (`PROGRAM --idn-helper NAME ARGS…`) runs it and returns its exit code, which `main`
/// returns at once. `None`: started as itself; go on. `program` names the program in the
/// line said for a helper it doesn't carry.
pub fn run_if_asked(program: &str) -> Option<ExitCode> {
    // Also in a helper's own process (one started by something other than IDN too): the
    // helpers it starts in turn are this program as well.
    if let Ok(me) = std::env::current_exe() {
        idn_common::paths::set_helper_program(me, vec![FLAG.to_owned()]);
    }
    // (Arguments that aren't UTF-8 are read lossily, as IDN's example does.)
    let mut args = std::env::args_os()
        .skip(1)
        .map(|a| a.to_string_lossy().into_owned());
    if args.next().as_deref() != Some(FLAG) {
        return None;
    }
    let name = args.next().unwrap_or_default();
    Some(run(program, &name, args))
}

/// Runs the helper `name` with `args` (its own arguments, after its name) in this process,
/// which was started for it, and returns its exit code. One this program doesn't carry: says
/// so ([`unknown`]) and returns [`UNKNOWN_EXIT`].
pub fn run(program: &str, name: &str, args: impl Iterator<Item = String>) -> ExitCode {
    match name {
        #[cfg(feature = "plugin-host")]
        "idn-plugin-host" => idn_plugin_host::main_with(args),
        _ => {
            drop(args);
            eprintln!("{}", unknown(program, name));
            ExitCode::from(UNKNOWN_EXIT)
        }
    }
}

/// The line said for a helper `name` this program doesn't carry (empty: no name given).
pub fn unknown(program: &str, name: &str) -> String {
    let names = carried();
    let what = if names.is_empty() {
        "none".to_owned()
    } else {
        names.join(", ")
    };
    if name.is_empty() {
        format!(
            "{program}: {FLAG} needs the name of one of IDN's helpers (this program carries: {what})"
        )
    } else {
        format!("{program}: this program carries no IDN helper named {name:?} (it carries: {what})")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A helper not carried, or no name: one line that names the program, the name asked for
    /// and the helpers it does carry.
    #[test]
    fn a_helper_not_carried_is_said_plainly() {
        let line = unknown("vesper", "idn-display");
        assert!(line.starts_with("vesper: "), "{line}");
        assert!(line.contains("\"idn-display\""), "{line}");
        let carried = if cfg!(feature = "plugin-host") {
            "it carries: idn-plugin-host)"
        } else {
            "it carries: none)"
        };
        assert!(line.ends_with(carried), "{line}");
        assert!(unknown("vesper", "").contains("--idn-helper needs the name"));
    }
}
