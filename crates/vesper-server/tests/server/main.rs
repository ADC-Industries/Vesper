//! The server's integration tests, built as ONE test binary.
//!
//! Every file here used to be its own `tests/*.rs` binary, and each one linked the whole server
//! (GPU rendering, FFmpeg, IDN) with full debug info, so building the tests was mostly linking.
//! One binary links once. GPU sharing is already process-wide (see `crates/render`), and each
//! test starts its own server on its own ports, so the modules can run side by side.
//!
//! Run one file's tests with a module filter, for example
//! `sg render -c "cargo test -p vesper-server --test server site::"`.
// Proving wgpu's types `Send` and `Sync` (idn-switcher's GPU compositor is built into the
// server) goes deeper than the default limit of 128.
#![recursion_limit = "256"]

mod common;

/// `IDN_VULKAN_ENCODE=off` for the whole test binary, as `vesper`'s `main` sets it (see
/// [`vesper_server::vulkan_encode_off`]; M-4). Set from an ELF constructor: it runs before
/// `main`, while the process has a single thread, so setting the environment is sound. (On
/// other platforms IDN's probe makes no Vulkan device.)
#[cfg(target_os = "linux")]
#[used]
#[unsafe(link_section = ".init_array")]
static VULKAN_ENCODE_OFF: extern "C" fn() = {
    extern "C" fn off() {
        vesper_server::vulkan_encode_off();
    }
    off
};

mod api;
mod audio;
mod audio_inputs;
mod builds;
mod cantor;
mod cantor_alerts;
mod cantor_bugrun1;
mod cantor_bugrun2;
mod cantor_bugrun4;
mod cantor_engine;
mod cantor_fields;
mod cantor_fx;
mod cantor_gate;
mod cantor_iem;
mod cantor_live;
mod cantor_live_3;
mod cantor_live_mix;
mod cantor_routing;
mod cantor_voice;
mod captions;
mod chords;
mod codex;
mod display_program;
mod display_side;
mod displays;
mod editing;
mod exports;
mod faults;
mod idn_e2e;
mod idn_fed_channel;
mod idn_helpers;
mod images;
mod language;
mod late_node;
mod lent_sync;
mod lifecycle;
mod list_times;
mod live_data;
mod live_sound;
mod live_sources;
mod looks;
mod macros;
mod masks;
mod mdns;
mod media_bins;
mod media_live;
mod omt;
mod pairing;
mod phone_packs;
mod phones;
mod pp_import;
mod prepare_gpu;
mod presence;
mod programs;
mod programs_desk;
mod programs_prepare;
mod programs_screens;
mod programs_switcher;
mod ready;
mod releases;
mod remote_compat;
mod reports;
mod screen_adjust;
mod screen_config;
mod screen_layouts;
mod screens_in_step;
mod scripture;
mod scripture_online;
mod services;
mod show_gaps;
mod show_options;
mod signage;
mod site;
mod soak;
mod songselect;
mod stage;
mod streaming;
mod themes;
mod transcripts;
mod transept;
mod transept_cantor;
mod transept_captions;
mod transept_documents;
mod transept_isos;
mod transept_rundowns;
mod transept_scenes;
mod transept_sound;
mod transept_streams;
mod transept_thumbs;
mod transept_vertical;
mod transept_video;
mod translate;
mod updates;
mod video;
mod websocket;
