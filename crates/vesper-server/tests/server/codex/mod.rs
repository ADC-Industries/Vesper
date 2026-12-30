//! Vesper Codex: the store and its layout (`codex/`, `machine/codex.json`), one module per
//! area. All on synthetic fixtures (`crate::common`).

mod backups;
mod box_status;
mod collections;
mod deletes;
mod dormant_upload;
mod duplicates;
mod export;
mod export_site;
mod fonts;
mod history;
mod keep;
mod library_link;
mod link_identity;
pub(crate) mod media;
mod media_convert;
mod media_prep;
mod migration;
mod multi_codex;
mod node_program;
mod originals;
mod packages;
mod pptx;
mod previews;
mod relink;
mod scripture;
mod search;
pub(crate) mod showbox;
mod showbox_backups;
mod site_presence;
mod versions;
mod write_once;
mod write_through;
