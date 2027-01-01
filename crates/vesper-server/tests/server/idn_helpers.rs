//! IDN's helpers as calls (IDN Beta72, `vesper_idn_host::helpers`): the `vesper` binary is the
//! desk's plugin host when started as `vesper --idn-helper idn-plugin-host`, in a process of its
//! own, before anything of the server; a helper it doesn't carry is said in one line and the
//! process exits 2.

use std::io::Read as _;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// The `vesper` binary.
fn vesper() -> Command {
    Command::new(env!("CARGO_BIN_EXE_vesper"))
}

/// Runs `cmd` with no input (closed), waits up to `limit` for it, and returns its exit code,
/// standard output and standard error. A process still running after `limit` is killed and
/// fails the test.
pub(crate) fn run(mut cmd: Command, limit: Duration) -> (Option<i32>, String, String) {
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("vesper starts");
    let end = Instant::now() + limit;
    let status = loop {
        if let Some(s) = child.try_wait().unwrap() {
            break s;
        }
        if Instant::now() > end {
            let _ = child.kill();
            let _ = child.wait();
            panic!("still running after {limit:?}");
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    let mut out = String::new();
    let mut err = String::new();
    child
        .stdout
        .take()
        .unwrap()
        .read_to_string(&mut out)
        .unwrap();
    child
        .stderr
        .take()
        .unwrap()
        .read_to_string(&mut err)
        .unwrap();
    (status.code(), out, err)
}

/// A helper the server doesn't carry (one of IDN's it never starts, or any other name), or none
/// at all: one line naming it and what the server carries, exit code 2, and nothing of the
/// server started (no log, no "--data" complaint).
#[test]
fn a_helper_the_server_doesnt_carry_is_refused_plainly() {
    for name in ["idn-display", "no-such-helper"] {
        let mut cmd = vesper();
        cmd.args(["--idn-helper", name, "--help"]);
        let (code, out, err) = run(cmd, Duration::from_secs(30));
        assert_eq!(code, Some(2), "{name}: {err}");
        assert_eq!(
            err.trim(),
            format!(
                "vesper: this program carries no IDN helper named {name:?} (it carries: idn-plugin-host)"
            ),
            "{name}"
        );
        assert!(out.is_empty(), "{out}");
    }
    let mut cmd = vesper();
    cmd.arg("--idn-helper");
    let (code, _, err) = run(cmd, Duration::from_secs(30));
    assert_eq!(code, Some(2), "{err}");
    assert!(err.contains("--idn-helper needs the name"), "{err}");
}

/// The desk's plugin host, the helper the server carries: started as `vesper --idn-helper
/// idn-plugin-host` with no arguments it serves the desk on its input until that input closes
/// (IDN's `idn_plugin_host::main_with`). With its input closed at once it ends by itself,
/// successfully, and it is the plugin host, not the server.
#[test]
fn the_plugin_host_is_the_server_program_itself() {
    let mut cmd = vesper();
    cmd.args(["--idn-helper", "idn-plugin-host"]);
    let (code, _, err) = run(cmd, Duration::from_secs(60));
    assert_eq!(code, Some(0), "{err}");
    assert!(!err.contains("carries no IDN helper"), "{err}");
    assert!(!err.contains("--data"), "the server started instead: {err}");
}
