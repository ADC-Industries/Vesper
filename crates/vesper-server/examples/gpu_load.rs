//! Experiment (lane P3, E3): the GPU work of another program beside the server's screens.
//!
//! `gpu_load [--thumbs [--rate N]] [--switcher] [--seconds N]`: see `vesper_server::gpu_load`.
#![recursion_limit = "256"]

use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};
use vesper_server::gpu_load::{Count, switcher, thumbnails};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let has = |n: &str| args.iter().any(|a| a == n);
    let num = |n: &str| -> Option<f64> {
        let i = args.iter().position(|a| a == n)?;
        args.get(i + 1)?.parse().ok()
    };
    let seconds = num("--seconds").unwrap_or(60.0);
    let rate = num("--rate").unwrap_or(0.0);
    let until = Some(Instant::now() + Duration::from_secs_f64(seconds));
    let (t, s) = (Count::default(), Count::default());
    std::thread::scope(|sc| {
        if has("--thumbs") {
            sc.spawn(|| thumbnails(until, rate, &t).expect("thumbnails"));
        }
        if has("--switcher") {
            sc.spawn(|| switcher(until, &s).expect("switcher"));
        }
    });
    println!(
        "thumbnails/s {:.1}; switcher frames/s {:.1}, late {}",
        t.made.load(Relaxed) as f64 / seconds,
        s.made.load(Relaxed) as f64 / seconds,
        s.late.load(Relaxed)
    );
}
