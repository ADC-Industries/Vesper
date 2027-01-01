//! `vesper prepare-gpu`, which the installers run before the new server starts: one line, an
//! end, and the shaders in the cache of the account that runs it, where a second run (as the
//! server's start) finds every one.

use crate::idn_helpers::run;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

/// (Compiling takes seconds, on a busy machine many.)
const LIMIT: Duration = Duration::from_secs(120);

/// `vesper prepare-gpu` with its account's folders in `home`: its exit code and what it said.
fn prepare(home: &Path, more: &[&str]) -> (Option<i32>, String) {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_vesper"));
    cmd.arg("prepare-gpu")
        .args(more)
        .env("HOME", home)
        .env("XDG_CACHE_HOME", home.join("cache"));
    let (code, out, err) = run(cmd, LIMIT);
    eprintln!("PREPARE {code:?} {out}{err}");
    (code, out)
}

fn files(dir: &Path) -> Vec<PathBuf> {
    let mut all = Vec::new();
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        if p.is_dir() {
            all.extend(files(&p));
        } else {
            all.push(p);
        }
    }
    all.sort();
    all
}

#[test]
fn the_shaders_are_made_once() {
    let home = tempfile::tempdir().unwrap();
    let (code, said) = prepare(home.path(), &[]);
    if said.contains("not prepared") {
        // (No GPU and no software one either: said, and nothing else happens.)
        assert_eq!(code, Some(1));
        return;
    }
    assert_eq!(code, Some(0));
    assert!(said.starts_with("GPU: ") && said.lines().count() == 1);
    // Nothing of the server was started.
    assert!(!home.path().join("machine").exists() && !home.path().join("portable").exists());
    if said.contains("none here") || cfg!(not(target_os = "linux")) {
        return;
    }
    // (Mesa's cache; another driver may keep its own elsewhere.)
    let made = files(&home.path().join("cache"));
    if made.is_empty() {
        return;
    }
    assert_eq!(prepare(home.path(), &[]).0, Some(0));
    assert_eq!(files(&home.path().join("cache")), made, "made again");
}

/// A server that is told to stay off the GPU (`VESPER_ARGS`) has nothing to prepare.
#[test]
fn a_server_without_the_gpu_needs_none() {
    let home = tempfile::tempdir().unwrap();
    let options = ["--listen", "127.0.0.1:1", "--software", "--no-mdns"];
    let (code, said) = prepare(home.path(), &options);
    assert_eq!(code, Some(0));
    assert!(said.contains("nothing to prepare") && said.lines().count() == 1);
    assert_eq!(files(home.path()), Vec::<PathBuf>::new());
}
