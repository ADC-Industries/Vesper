//! The Launcher's own log on its local API, `GET /launcher/v1/log?maxBytes=` → `LogTail`
//! (JSON): the end of its `--log-file` (Windows' scheduled task writes one), else on Linux
//! systemd's journal of `vesper-launcher.service` when the service runs it. The site's server
//! on this machine passes it on to its admins (`GET /api/v1/server-machine/log`).

use axum::Router;
use axum::extract::Query;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use protocol::LogTail;
use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// The most bytes given (4 MiB).
pub const MAX: u64 = 4 << 20;
/// What is given without `maxBytes` (256 KiB).
pub const DEFAULT: u64 = 256 << 10;
/// The Launcher's systemd unit on Linux.
pub const UNIT: &str = "vesper-launcher.service";

static FILE: OnceLock<PathBuf> = OnceLock::new();

/// The log file the Launcher writes (`--log-file`), once it is open.
pub fn set_file(path: PathBuf) {
    let _ = FILE.set(path);
}

/// The route (no state; merged into [`crate::api::router`]).
pub fn routes<S: Clone + Send + Sync + 'static>() -> Router<S> {
    Router::new().route("/launcher/v1/log", get(log))
}

async fn log(Query(q): Query<HashMap<String, String>>) -> Response {
    let max = q
        .get("maxBytes")
        .and_then(|n| n.parse::<u64>().ok())
        .unwrap_or(DEFAULT)
        .clamp(1, MAX);
    let file = FILE.get().cloned();
    let t = tokio::task::spawn_blocking(move || own(file.as_deref(), max))
        .await
        .unwrap_or_default();
    axum::Json(t).into_response()
}

/// The Launcher's log: the file, else the journal (a systemd service), else nothing to read.
fn own(file: Option<&Path>, max: u64) -> LogTail {
    if let Some(f) = file {
        return match tail_file(f, max) {
            Ok(t) => t,
            Err(e) => none(format!("can't read the log file {}: {e}", f.display())),
        };
    }
    if cfg!(target_os = "linux") && std::env::var_os("INVOCATION_ID").is_some() {
        return journal(max);
    }
    none("the Launcher writes its log to its console (it runs without --log-file)".into())
}

fn none(note: String) -> LogTail {
    LogTail {
        source: "none".into(),
        note: Some(note),
        ..LogTail::default()
    }
}

/// The last `max` bytes of the file at `path` at most, from a line's start.
pub fn tail_file(path: &Path, max: u64) -> std::io::Result<LogTail> {
    let mut f = std::fs::File::open(path)?;
    let size = f.metadata()?.len();
    let from = size.saturating_sub(max);
    f.seek(SeekFrom::Start(from))?;
    let mut raw = Vec::with_capacity((size - from) as usize);
    f.take(max).read_to_end(&mut raw)?;
    let (text, cut) = from_line_start(&raw, from > 0);
    Ok(LogTail {
        text,
        truncated: from > 0 || cut,
        size,
        source: "file".into(),
        path: Some(path.display().to_string()),
        note: None,
    })
}

/// The text of `raw`, from its first whole line when `partial` (without a line break, all
/// of it).
pub fn from_line_start(raw: &[u8], partial: bool) -> (String, bool) {
    let start = if partial {
        // No whole line after the first line break (one long line): the window as it is.
        match raw.iter().position(|&b| b == b'\n') {
            Some(p) if p + 1 < raw.len() => p + 1,
            _ => 0,
        }
    } else {
        0
    };
    (
        String::from_utf8_lossy(&raw[start..]).into_owned(),
        start > 0,
    )
}

/// The journal's last lines of [`UNIT`] (2000 at most), cut to `max` bytes.
fn journal(max: u64) -> LogTail {
    let out = std::process::Command::new("journalctl")
        .args(["--no-pager", "-o", "short-iso", "-n", "2000", "-u", UNIT])
        .output();
    match out {
        Ok(o) if o.status.success() => {
            let b = o.stdout;
            let from = b.len().saturating_sub(max as usize);
            let (text, _) = from_line_start(&b[from..], from > 0);
            LogTail {
                text,
                // (2000 lines: older ones are in the journal.)
                truncated: true,
                size: b.len() as u64,
                source: "journal".into(),
                path: None,
                note: None,
            }
        }
        Ok(o) => none(format!(
            "journalctl failed: {}",
            String::from_utf8_lossy(&o.stderr).trim()
        )),
        Err(e) => none(format!("can't run journalctl: {e}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_end_of_the_log_file_from_a_whole_line() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("launcher.log");
        std::fs::write(&p, "one\ntwo\nthree\nfour\n").unwrap();
        let t = tail_file(&p, 1 << 20).unwrap();
        assert_eq!(t.text, "one\ntwo\nthree\nfour\n");
        assert!(!t.truncated);
        assert_eq!((t.size, t.source.as_str()), (19, "file"));
        let t = tail_file(&p, 9).unwrap();
        assert_eq!(t.text, "four\n", "from the next whole line");
        assert!(t.truncated);
        assert!(tail_file(&d.path().join("missing.log"), 10).is_err());
        let t = own(Some(&d.path().join("missing.log")), 10);
        assert_eq!(t.source, "none");
        assert!(t.note.unwrap().contains("can't read"));
    }

    #[tokio::test]
    async fn the_route_answers_a_log_tail() {
        use tower::ServiceExt;
        let app: Router = routes();
        let r = app
            .oneshot(
                axum::http::Request::get("/launcher/v1/log?maxBytes=100")
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(r.status(), 200);
        let b = axum::body::to_bytes(r.into_body(), 1 << 20).await.unwrap();
        let t: LogTail = serde_json::from_slice(&b).unwrap();
        assert!(
            ["file", "journal", "none"].contains(&t.source.as_str()),
            "{t:?}"
        );
        assert!(t.text.len() <= 100);
    }
}
