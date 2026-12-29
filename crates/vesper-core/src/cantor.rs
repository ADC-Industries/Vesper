//! Where Vesper Cantor's files are, under the data folder: its desk (`vesper-desk`) writes
//! them, the Codex's settings backups hold them as one item. And the name of the bus the stream is
//! mixed on, which the desk and Transept both know.

/// The desk's bus the stream is mixed on, as its settings and Transept's name it.
pub const STREAM_BUS: &str = "stream";

/// Vesper Cantor's settings file.
pub const CANTOR_KEY: &str = "machine/cantor.json";
/// The desk's own folder (its engine's files), bundled into [`CANTOR_KEY`]'s item.
pub const CANTOR_DESK_DIR: &str = "machine/cantor";
/// The member of [`CANTOR_KEY`]'s item that bundles the desk's files: `{file name: JSON}`.
pub const CANTOR_BUNDLE: &str = "desk";

/// Whether `name` is a file of the desk's folder a Cantor bundle holds: a plain `*.json`
/// name (no folders, not hidden).
pub fn cantor_desk_file(name: &str) -> bool {
    name.strip_suffix(".json").is_some_and(|stem| {
        !stem.is_empty()
            && !stem.starts_with('.')
            && stem
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
    })
}
