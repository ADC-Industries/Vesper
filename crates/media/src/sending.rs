//! What Vesper's recordings and streams share, whoever makes them (a screen's, Transept's):
//! the machine's encoder for a codec, the names of files, and stream URLs without their
//! secrets.

use idn_ffmpeg::Ffmpeg;
use idn_ffmpeg::gateway::DestinationStatus;
use idn_open_protocol::codec::Codec;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// The machine's FFmpeg encoding `codec`: its GPU's encoder, else its CPU's; `None` when
/// neither takes it. With the encoder's name for people.
pub fn encoder_for(codec: Codec) -> Option<(Arc<Ffmpeg>, String)> {
    let ff = crate::machine_ffmpeg();
    if let Some((_, b)) = ff.encoders().iter().find(|e| e.0 == codec) {
        return Some((
            Arc::new(ff.with_decoder(ff.decoding())),
            b.label().to_string(),
        ));
    }
    let (_, b) = ff.cpu_encoders().iter().find(|e| e.0 == codec)?;
    let cpu = ff.for_output(
        idn_open_protocol::node::video::Processor::Cpu,
        idn_open_protocol::node::video::Format::Auto,
    );
    Some((Arc::new(cpu), format!("{} (CPU)", b.label())))
}

/// The file a recording asked for at `asked` is really written to, as its gateway says
/// (`status`): IDN never writes over a file, so a name taken since it was picked becomes the
/// next free one ("NAME (2).mp4") with the first picture.
pub fn written_to(asked: &Path, status: Option<&DestinationStatus>) -> PathBuf {
    status.map_or_else(|| asked.to_path_buf(), |s| PathBuf::from(&s.target))
}

/// A file's name, for people.
pub fn name_of(file: &Path) -> String {
    file.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// An SRT URL with its query values hidden (passphrases, stream IDs).
pub fn redact_srt(url: &str) -> String {
    match url.split_once('?') {
        None => url.to_string(),
        Some((base, q)) => {
            let q: Vec<String> = q
                .split('&')
                .map(|kv| match kv.split_once('=') {
                    Some((k, _)) => format!("{k}={HIDDEN}"),
                    None => kv.to_string(),
                })
                .collect();
            format!("{base}?{}", q.join("&"))
        }
    }
}

/// An SRT URL with a query value that is the hidden marker `***` (see [`redact_srt`]).
pub fn srt_has_hidden_value(url: &str) -> bool {
    url.split_once('?').is_some_and(|(_, q)| {
        q.split('&')
            .any(|kv| kv.split_once('=').is_some_and(|(_, v)| v == HIDDEN))
    })
}

/// A hidden SRT query value, as clients see it.
const HIDDEN: &str = "***";

/// `url` with its hidden query values (`k=***`) taken from `saved`'s (where `saved` has `k`).
pub fn unredact_srt(url: &str, saved: &str) -> String {
    let Some((base, q)) = url.split_once('?') else {
        return url.to_string();
    };
    let saved_q = saved.split_once('?').map(|x| x.1).unwrap_or("");
    let value = |k: &str| {
        saved_q
            .split('&')
            .filter_map(|kv| kv.split_once('='))
            .find(|(sk, _)| *sk == k)
            .map(|(_, v)| v)
    };
    let q: Vec<String> = q
        .split('&')
        .map(|kv| match kv.split_once('=') {
            Some((k, v)) if v == HIDDEN => format!("{k}={}", value(k).unwrap_or(v)),
            _ => kv.to_string(),
        })
        .collect();
    format!("{base}?{}", q.join("&"))
}

/// The server a URL names: its scheme, host and port (lowercase), without user info, path or
/// query. A saved secret is kept only for the same server.
pub fn server_of(url: &str) -> String {
    let (scheme, rest) = url.split_once("://").unwrap_or(("", url));
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    format!(
        "{}://{}",
        scheme.to_ascii_lowercase(),
        host.to_ascii_lowercase()
    )
}

/// A file name part made of the screen's name (letters, digits, spaces, `-`, `_`).
pub fn file_safe(name: &str) -> String {
    let s: String = name
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' || c == '_' || c == ' ' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let s = s.trim().to_string();
    if s.is_empty() { "Screen".into() } else { s }
}

/// Local date and time for file names (`2026-11-25 14-03-07`), UTC where the offset is
/// unknown.
pub fn stamp() -> String {
    chrono::Local::now().format("%Y-%m-%d %H-%M-%S").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn srt_query_values_are_hidden() {
        assert_eq!(
            redact_srt("srt://192.0.2.10:9000?streamid=abc&passphrase=secret1234"),
            "srt://192.0.2.10:9000?streamid=***&passphrase=***"
        );
        assert_eq!(redact_srt("srt://192.0.2.10:9000"), "srt://192.0.2.10:9000");
    }

    #[test]
    fn stamps_look_like_dates() {
        let s = stamp();
        assert_eq!(s.len(), 19, "{s}");
        assert_eq!(&s[4..5], "-");
    }

    /// F05-6: file names carry the local time (not UTC).
    #[test]
    fn stamps_are_in_local_time() {
        let mut got = Vec::new();
        for _ in 0..3 {
            let want = chrono::Local::now().format("%Y-%m-%d %H-%M-%S").to_string();
            let s = stamp();
            if s == want {
                return;
            }
            got.push((s, want));
        }
        panic!("{got:?}");
    }
}
