//! `vesper prepare-gpu`: the shaders of the server's programs compiled once by the GPU's driver,
//! so that they are in the driver's cache on disk when the server starts. The installers run it
//! after an install or an update, before the new server starts (docs/PACKAGING.md, "The first
//! start").
//!
//! It counts only when run as the server is: the same account, `HOME` and `XDG_CACHE_HOME` (the
//! driver's cache is the account's), and on the same GPU, which the device it shares with the
//! server sees to ([`render::prepare_gpu`]). It starts nothing and is a process of its own, so
//! what the driver takes to compile (several hundred MB) is gone with it.
//!
//! One line says what came of it. No GPU is no error: there is nothing to prepare then.

use render::AdapterSummary;
use std::process::ExitCode;
use std::time::Instant;

/// `vesper prepare-gpu`.
pub const SUBCOMMAND: &str = "prepare-gpu";

/// The server's option that keeps it off the GPU. (The installers pass the server's options:
/// the others change nothing here.)
const SOFTWARE: &str = "--software";

/// Does `vesper prepare-gpu` when that is what was asked (`None`: it wasn't). Call it before any
/// thread exists, after [`crate::vulkan_encode_off`].
pub fn run_if_asked() -> Option<ExitCode> {
    let mut args = std::env::args_os().skip(1);
    if args.next().is_none_or(|a| a != SUBCOMMAND) {
        return None;
    }
    if args.any(|a| a == SOFTWARE) {
        println!("GPU: nothing to prepare, the server doesn't use it ({SOFTWARE})");
        return Some(ExitCode::SUCCESS);
    }
    let started = Instant::now();
    let done = prepare();
    let secs = started.elapsed().as_secs_f64();
    Some(match done {
        Ok(what) => {
            println!("GPU: {what} ({secs:.1} s)");
            ExitCode::SUCCESS
        }
        Err(e) => {
            println!("GPU: not prepared, the server's first start takes longer: {e:#}");
            ExitCode::FAILURE
        }
    })
}

fn prepare() -> anyhow::Result<String> {
    let (device, queue, gpu) = render::prepare_gpu()?;
    if gpu.is_software {
        // (Transept composites without a GPU then.)
        return Ok(nothing(&gpu));
    }
    let left_out = crate::switcher::prepare_gpu((device, queue)).map_err(|e| anyhow::anyhow!(e))?;
    Ok(ready(&gpu, &left_out))
}

fn nothing(gpu: &AdapterSummary) -> String {
    format!("none here, only {}", gpu.name)
}

fn ready(gpu: &AdapterSummary, left_out: &[String]) -> String {
    let mut s = format!("{} is ready", gpu.name);
    if !left_out.is_empty() {
        s += &format!(", without {}", left_out.join("; "));
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_line_says_what_came_of_it() {
        let gpu = AdapterSummary {
            name: "Synthetic GPU 7".into(),
            backend: "Vulkan".into(),
            device_type: "IntegratedGpu".into(),
            driver: String::new(),
            vendor: 0,
            device: 0,
            pci_bus: String::new(),
            is_software: false,
        };
        assert_eq!(ready(&gpu, &[]), "Synthetic GPU 7 is ready");
        let left = ["HDR: no f64".to_owned(), "scaling: too small".to_owned()];
        assert_eq!(
            ready(&gpu, &left),
            "Synthetic GPU 7 is ready, without HDR: no f64; scaling: too small"
        );
        assert_eq!(nothing(&gpu), "none here, only Synthetic GPU 7");
    }
}
