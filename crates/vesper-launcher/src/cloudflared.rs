//! `cloudflared` for remote access's Cloudflare Tunnel (`docs/REMOTE-ACCESS-PLAN.md`): not
//! bundled with Vesper. While the site's Site Manager in this machine's Vesper server runs a
//! tunnel (the server notes it in `<server data>/machine/remote-access-tunnel.json`, `mode`
//! not `off`, whenever it reads or changes the Site Manager's remote access), the Launcher
//! installs Cloudflare's official build and keeps it updated:
//!
//! - **Which build:** the latest release of `cloudflare/cloudflared` on GitHub:
//!   `cloudflared-linux-amd64.deb` (installed with apt as the Launcher's own packages are,
//!   waiting for dpkg's lock: `/usr/bin/cloudflared`, on the
//!   server's `PATH`) or `cloudflared-windows-amd64.exe` (put at
//!   `%ProgramFiles%\cloudflared\cloudflared.exe`). The server tells its Site Manager the
//!   path it finds (`vesper_site::remote::find_cloudflared`), and IDN (since v0.4.28-Beta63)
//!   also looks in that folder itself every minute, so an install while it runs needs no
//!   restart.
//!   Other platforms: nothing is installed (the server says "cloudflared not installed").
//! - **Verified:** the download's SHA-256 must be the one Cloudflare publishes in the release's
//!   notes (`<asset>: <sha256>`); a release without it, or a mismatch, installs nothing.
//! - **Kept updated:** looked at every [`CHECK_EVERY`] while the tunnel is on (the file every
//!   [`LOOK_EVERY`]); a newer release than `cloudflared --version` says is installed. Nothing
//!   is removed when the tunnel is turned off.

use crate::config::DpkgConfig;
#[cfg(not(windows))]
use crate::config::InstallKind;
#[cfg(not(windows))]
use crate::install;
use crate::launcher::Launcher;
use sha2::Digest as _;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Cloudflare's latest release on GitHub.
pub const LATEST: &str = "https://api.github.com/repos/cloudflare/cloudflared/releases/latest";
/// How often the server's setting is looked at.
pub const LOOK_EVERY: Duration = Duration::from_secs(60);
/// How often a newer release is looked for while the tunnel is on (and after a failure).
pub const CHECK_EVERY: Duration = Duration::from_secs(6 * 3600);
/// The largest download taken.
const MAX_BYTES: u64 = 200 * 1024 * 1024;

/// This platform's asset of a cloudflared release; `None`: none is installed here.
pub fn asset_name() -> Option<&'static str> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("linux", "x86_64") => Some("cloudflared-linux-amd64.deb"),
        ("windows", "x86_64") => Some("cloudflared-windows-amd64.exe"),
        _ => None,
    }
}

/// The server at `server_data_dir` noted that its Site Manager runs a Cloudflare Tunnel
/// (`vesper_site::remote::TUNNEL_FILE`).
pub fn tunnel_wanted(server_data_dir: &Path) -> bool {
    let file = server_data_dir
        .join("machine")
        .join("remote-access-tunnel.json");
    let Ok(b) = std::fs::read(file) else {
        return false;
    };
    let Ok(v) = serde_json::from_slice::<serde_json::Value>(&b) else {
        return false;
    };
    v["mode"].as_str().is_some_and(|m| m != "off")
}

/// The SHA-256 Cloudflare publishes for `asset` in a release's notes (`asset: <hex>`).
pub fn published_sha256(notes: &str, asset: &str) -> Option<String> {
    notes.lines().find_map(|l| {
        let (name, hex) = l
            .trim()
            .trim_start_matches(['-', '*', ' '])
            .split_once(':')?;
        let hex = hex.trim().to_ascii_lowercase();
        (name.trim() == asset && hex.len() == 64 && hex.bytes().all(|b| b.is_ascii_hexdigit()))
            .then_some(hex)
    })
}

/// `cloudflared --version`'s version (`cloudflared version 2025.11.1 (built …)`).
pub fn version_of(output: &str) -> Option<String> {
    let mut words = output.split_whitespace();
    words.find(|w| *w == "version")?;
    words.next().map(str::to_owned)
}

/// Where the installed program is.
fn program() -> PathBuf {
    if cfg!(windows) {
        windows_target().unwrap_or_else(|| PathBuf::from("cloudflared.exe"))
    } else {
        PathBuf::from("cloudflared")
    }
}

/// `%ProgramFiles%\cloudflared\cloudflared.exe`.
fn windows_target() -> Option<PathBuf> {
    std::env::var_os("ProgramFiles")
        .map(|d| PathBuf::from(d).join("cloudflared").join("cloudflared.exe"))
}

/// The installed version, if any.
fn installed() -> Option<String> {
    let out = std::process::Command::new(program())
        .arg("--version")
        .output()
        .ok()?;
    version_of(&String::from_utf8_lossy(&out.stdout))
        .or_else(|| version_of(&String::from_utf8_lossy(&out.stderr)))
}

/// What a check did.
#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The installed version is the latest.
    UpToDate(String),
    /// This version was installed.
    Installed(String),
}

/// Installs or updates cloudflared (blocking): the latest release, verified, into place (on
/// Linux with apt like the Launcher's own packages, `dpkg`: waiting for another dpkg or apt
/// run to end).
pub fn ensure(work_dir: &Path, dpkg: &DpkgConfig) -> Result<Outcome, String> {
    let asset = asset_name().ok_or("no cloudflared build for this platform")?;
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_recv_response(Some(Duration::from_secs(30)))
        .timeout_per_read(Some(Duration::from_secs(60)))
        .user_agent(format!("vesper-launcher/{}", crate::VERSION))
        .build()
        .into();
    let mut r = agent
        .get(LATEST)
        .header("Accept", "application/vnd.github+json")
        .call()
        .map_err(|e| format!("asking GitHub for cloudflared's release: {e}"))?;
    let text = r
        .body_mut()
        .with_config()
        .limit(4 * 1024 * 1024)
        .read_to_string()
        .map_err(|e| format!("cloudflared's release: {e}"))?;
    let release: serde_json::Value =
        serde_json::from_str(&text).map_err(|e| format!("cloudflared's release: {e}"))?;
    let tag = release["tag_name"]
        .as_str()
        .ok_or("cloudflared's release has no tag")?
        .to_string();
    if installed().as_deref() == Some(tag.as_str()) {
        return Ok(Outcome::UpToDate(tag));
    }
    let want = published_sha256(release["body"].as_str().unwrap_or(""), asset)
        .ok_or_else(|| format!("cloudflared {tag}: no published SHA-256 for {asset}"))?;
    let url = release["assets"]
        .as_array()
        .and_then(|a| a.iter().find(|x| x["name"] == asset))
        .and_then(|x| x["browser_download_url"].as_str())
        .ok_or_else(|| format!("cloudflared {tag} has no {asset}"))?
        .to_string();
    if !url.starts_with("https://github.com/cloudflare/cloudflared/releases/download/") {
        return Err(format!(
            "cloudflared {tag}: unexpected download address {url}"
        ));
    }
    std::fs::create_dir_all(work_dir).map_err(|e| e.to_string())?;
    let file = work_dir.join(asset);
    let resp = agent
        .get(&url)
        .call()
        .map_err(|e| format!("downloading {asset}: {e}"))?;
    let mut reader = resp.into_body().into_reader();
    let mut out = std::fs::File::create(&file).map_err(|e| e.to_string())?;
    let mut h = sha2::Sha256::new();
    let mut buf = vec![0u8; 256 * 1024];
    let mut total = 0u64;
    loop {
        let n = reader
            .read(&mut buf)
            .map_err(|e| format!("downloading {asset}: {e}"))?;
        if n == 0 {
            break;
        }
        total += n as u64;
        if total > MAX_BYTES {
            let _ = std::fs::remove_file(&file);
            return Err(format!("{asset} is larger than expected"));
        }
        h.update(&buf[..n]);
        std::io::Write::write_all(&mut out, &buf[..n]).map_err(|e| e.to_string())?;
    }
    drop(out);
    let got: String = h.finalize().iter().map(|b| format!("{b:02x}")).collect();
    if got != want {
        let _ = std::fs::remove_file(&file);
        return Err(format!(
            "{asset} of cloudflared {tag} doesn't match Cloudflare's published SHA-256: not installed"
        ));
    }
    let res = install(&file, dpkg);
    let _ = std::fs::remove_file(&file);
    res?;
    Ok(Outcome::Installed(tag))
}

/// Installs the verified `.deb` as the Launcher installs its own packages
/// ([`install::run_system_installer`]: apt, waiting for dpkg's lock while another dpkg or apt
/// run holds it, then trying again if one took it in between), not a bare `dpkg -i` that fails
/// at once on the lock (bug run 3).
#[cfg(not(windows))]
fn install(file: &Path, dpkg: &DpkgConfig) -> Result<(), String> {
    install::run_system_installer(
        &InstallKind::Deb { units: Vec::new() },
        file,
        &[],
        dpkg,
        false,
    )
    .map_err(|e| format!("installing cloudflared: {e}"))
}

#[cfg(windows)]
fn install(file: &Path, _dpkg: &DpkgConfig) -> Result<(), String> {
    let target = windows_target().ok_or("ProgramFiles isn't set")?;
    let dir = target.parent().ok_or("no folder")?;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    // A running cloudflared.exe can be renamed, not replaced or deleted: the old one goes aside
    // under a name of its own (a copy put aside before may still run: never reused), and is
    // deleted once nothing runs it ([`clean_old`]).
    clean_old(dir);
    if target.exists() {
        let old = dir.join(old_name(std::time::SystemTime::now()));
        std::fs::rename(&target, &old).map_err(|e| e.to_string())?;
    }
    std::fs::copy(file, &target).map_err(|e| e.to_string())?;
    Ok(())
}

/// The name an old `cloudflared.exe` is put aside under: unique per update
/// (`cloudflared.<seconds>.<nanoseconds>.old`).
pub fn old_name(at: std::time::SystemTime) -> String {
    let d = at.duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    format!("cloudflared.{}.{:09}.old", d.as_secs(), d.subsec_nanos())
}

/// Whether `name` is an old copy put aside by an update (this release's names, or the single
/// `cloudflared.exe.old` an earlier Launcher used).
pub fn is_old_copy(name: &str) -> bool {
    name.eq_ignore_ascii_case("cloudflared.exe.old")
        || (name.starts_with("cloudflared.") && name.ends_with(".old"))
}

/// Deletes the old copies in `dir` that nothing runs any more (one still running can't be
/// deleted on Windows: it stays until a later look).
pub fn clean_old(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        if is_old_copy(&e.file_name().to_string_lossy()) {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

/// The Launcher's loop: while the server's tunnel is on, cloudflared installed and kept
/// updated.
pub async fn run(l: Arc<Launcher>) {
    let mut last: Option<Instant> = None;
    // Old copies an earlier update put aside, once nothing runs them (Windows).
    if cfg!(windows)
        && let Some(dir) = windows_target().and_then(|t| t.parent().map(Path::to_path_buf))
    {
        let _ = tokio::task::spawn_blocking(move || clean_old(&dir)).await;
    }
    loop {
        let data = l.config().system.server_data_dir.clone();
        let due = last.is_none_or(|t| t.elapsed() >= CHECK_EVERY);
        if asset_name().is_some() && due && tunnel_wanted(&data) {
            let work = l.config().state_dir.join("cloudflared");
            let dpkg = l.config().dpkg.clone();
            last = Some(Instant::now());
            match tokio::task::spawn_blocking(move || ensure(&work, &dpkg)).await {
                Ok(Ok(Outcome::Installed(v))) => {
                    tracing::info!("cloudflared {v} installed for the Cloudflare Tunnel")
                }
                Ok(Ok(Outcome::UpToDate(v))) => tracing::debug!("cloudflared {v} is current"),
                Ok(Err(e)) => tracing::warn!("cloudflared: {e}"),
                Err(e) => tracing::warn!("cloudflared: {e}"),
            }
        } else if !tunnel_wanted(&data) {
            // Turned on again later: looked at at once.
            last = None;
        }
        tokio::time::sleep(LOOK_EVERY).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checksums_from_the_release_notes() {
        let hex = "a".repeat(64);
        let notes = format!(
            "SHA256 Checksums:\n```\ncloudflared-linux-amd64: {}\ncloudflared-linux-amd64.deb: {hex}\ncloudflared-windows-amd64.exe: {}\n```",
            "b".repeat(64),
            "C".repeat(64)
        );
        assert_eq!(
            published_sha256(&notes, "cloudflared-linux-amd64.deb"),
            Some(hex)
        );
        assert_eq!(
            published_sha256(&notes, "cloudflared-windows-amd64.exe"),
            Some("c".repeat(64))
        );
        assert_eq!(
            published_sha256(&notes, "cloudflared-linux-arm64.deb"),
            None
        );
        assert_eq!(
            published_sha256("x.deb: 1234", "x.deb"),
            None,
            "not a SHA-256"
        );
    }

    #[test]
    fn old_copies_have_names_of_their_own_and_are_cleaned_up() {
        let t = std::time::UNIX_EPOCH + Duration::from_nanos(1_700_000_000_000_000_042);
        let a = old_name(t);
        assert_eq!(a, "cloudflared.1700000000.000000042.old");
        assert_ne!(
            a,
            old_name(t + Duration::from_nanos(1)),
            "a second update: another name"
        );
        assert!(is_old_copy(&a) && is_old_copy("cloudflared.exe.old"));
        assert!(!is_old_copy("cloudflared.exe") && !is_old_copy("other.old"));
        let dir = std::env::temp_dir().join(format!("vesper-cf-old-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for f in [a.as_str(), "cloudflared.exe.old", "cloudflared.exe"] {
            std::fs::write(dir.join(f), b"x").unwrap();
        }
        clean_old(&dir);
        let left: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(left, ["cloudflared.exe"], "only the program stays");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn versions() {
        assert_eq!(
            version_of("cloudflared version 2025.11.1 (built 2025-11-07-1200 UTC)").as_deref(),
            Some("2025.11.1")
        );
        assert_eq!(version_of("nothing here"), None);
    }

    #[test]
    fn wanted_only_with_the_tunnel_on() {
        let d = std::env::temp_dir().join(format!("launcher-cfd-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(d.join("machine")).unwrap();
        assert!(!tunnel_wanted(&d), "no file");
        let put = |v: serde_json::Value| {
            std::fs::write(d.join("machine/remote-access-tunnel.json"), v.to_string()).unwrap()
        };
        put(serde_json::json!({"mode": "off"}));
        assert!(!tunnel_wanted(&d));
        put(serde_json::json!({"mode": "quick"}));
        assert!(tunnel_wanted(&d));
        put(serde_json::json!({"mode": "token"}));
        assert!(tunnel_wanted(&d));
        // The file from before the Site Manager owned remote access means nothing now.
        std::fs::write(
            d.join("machine/remote-access-tunnel.json"),
            serde_json::json!({"enabled": true, "tunnel": {"mode": "token"}}).to_string(),
        )
        .unwrap();
        assert!(!tunnel_wanted(&d));
        std::fs::remove_dir_all(&d).ok();
    }
}
