//! IDN's media worker: FFmpeg in a process of its own, one a job, for the media library's file
//! details, thumbnails and preview copies and the offline desk's MP3, Opus and FLAC exports, so
//! that a file that crashes a decoder never ends the server.
//!
//! The packages ship IDN's own, `idn-codec` in IDN's programs folder
//! (`vesper_idn_host::programs`), and IDN finds it there. A development build has none beside
//! it, and the tests neither: the `vesper` program carries the same worker as a call
//! ([`run_if_asked`]) and is used where `idn-codec` is missing ([`stand_in`]).

use std::path::PathBuf;
use std::process::ExitCode;

/// The argument that makes a `vesper` process the media worker: `vesper --idn-media-worker …`.
pub const FLAG: &str = "--idn-media-worker";

/// The media worker's whole run, when this process was started as one (`main` returns the code
/// at once; before any thread and anything of the server).
pub fn run_if_asked() -> Option<ExitCode> {
    let mut args = std::env::args_os()
        .skip(1)
        .map(|a| a.to_string_lossy().into_owned());
    (args.next().as_deref() == Some(FLAG)).then(|| idn_ffmpeg::media::worker::main_with(args))
}

/// `vesper` (a `vesper` program) is IDN's media worker in this process unless IDN's programs
/// folder has `idn-codec`. `false`: it has, or another worker was given before.
pub fn stand_in(vesper: PathBuf) -> bool {
    let codec = vesper_idn_host::programs::exe_name("idn-codec");
    let shipped = vesper_idn_host::programs::dir().is_some_and(|d| d.join(codec).is_file());
    !shipped && idn_common::media_worker::set_program(vesper, vec![FLAG.to_owned()])
}
