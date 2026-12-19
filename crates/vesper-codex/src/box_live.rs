//! What is in use on the site's show boxes, as each tells its Codex (`vesper_codex::link`'s
//! [`super::link::HelloRequest::live`]): the content documents live on the box now, from its
//! [`super::Server::live_documents`], the same list the Codex box asks of itself. The Codex uses
//! it only to answer "in use" for a document or bin that another campus deleted for every campus.
//! While it is in use on any box, it stays out of the trash
//! ([`super::content_readback::in_use`], [`super::bin_sets::bin_in_use`]).
//!
//! **When a box sends it.** With every poll of the Codex it shows. When its list changes, it
//! sends it again once the list has held for [`SETTLE`], and at most every [`SETTLE`].
//!
//! **How long it counts.** A box's last report counts while the box is online: for the Codex's
//! `box_live_ttl` after it was told (`CodexOptions`; by default
//! [`super::link::MIRROR_TTL`], 10 minutes, the same "online" the Codex uses for the boxes'
//! other reports). A box that is offline, or whose report has expired, uses nothing. So does a
//! box on an older version, which sends no such report.
//!
//! **Trust.** A report comes from a paired box of the site (the link answers no one else). It is
//! bounded ([`MAX_DOCUMENTS`] entries; the ids are UUIDs or the report doesn't parse) and only
//! ever answers "in use".

use model::{CollectionId, DocumentKind};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// The most documents one box's report may name: a report with more is not taken. A box has a
/// handful live at once (a presentation and its playlist on the slide and announcement layers,
/// media on three layers).
pub const MAX_DOCUMENTS: usize = 64;

/// A changed list is sent once it has held this long, and at most this often.
pub const SETTLE: Duration = Duration::from_secs(2);

/// A show box's documents in use now, as it tells its Codex ([`super::link::HelloRequest::live`]).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BoxLive {
    /// The collection the box shows: the documents are this collection's.
    pub collection: CollectionId,
    /// The documents live on it ([`super::Server::live_documents`]): the presentation of a
    /// live slide or announcement, the playlist it was triggered from, and the media assets on
    /// the media, slide-media and audio layers. A live playlist's presentations count as in use
    /// too; the Codex works those out from its own copy of the playlist.
    #[serde(default)]
    pub documents: Vec<LiveDocument>,
}

/// One document in a [`BoxLive`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveDocument {
    pub kind: DocumentKind,
    pub id: uuid::Uuid,
}

impl BoxLive {
    /// The report for `live` (a box's [`super::Server::live_documents`]) in `collection`,
    /// without repeats, cut to [`MAX_DOCUMENTS`].
    pub fn new(collection: CollectionId, live: &[(DocumentKind, uuid::Uuid)]) -> BoxLive {
        let mut documents: Vec<LiveDocument> = Vec::new();
        for &(kind, id) in live {
            let d = LiveDocument { kind, id };
            if !documents.contains(&d) && documents.len() < MAX_DOCUMENTS {
                documents.push(d);
            }
        }
        BoxLive {
            collection,
            documents,
        }
    }
}

/// The boxes' last reports on the Codex, by the box's fingerprint in the site.
#[derive(Debug, Default)]
pub struct BoxLiveStore {
    by_box: HashMap<String, (Instant, BoxLive)>,
}

impl BoxLiveStore {
    /// Box `fingerprint` told `live` at `now`. It replaces that box's last report. Reports that
    /// are `ttl` old go. Whether it was taken (not when over [`MAX_DOCUMENTS`]).
    pub fn note(&mut self, fingerprint: &str, live: BoxLive, now: Instant, ttl: Duration) -> bool {
        self.by_box
            .retain(|_, (at, _)| now.saturating_duration_since(*at) < ttl);
        if live.documents.len() > MAX_DOCUMENTS {
            return false;
        }
        self.by_box.insert(fingerprint.to_string(), (now, live));
        true
    }

    /// The documents of `collection` in use at `now` on the boxes whose report is younger than
    /// `ttl` (the boxes online), without repeats.
    pub fn in_use(
        &self,
        collection: CollectionId,
        now: Instant,
        ttl: Duration,
    ) -> Vec<(DocumentKind, uuid::Uuid)> {
        let mut out = Vec::new();
        for (at, live) in self.by_box.values() {
            if live.collection != collection || now.saturating_duration_since(*at) >= ttl {
                continue;
            }
            for d in &live.documents {
                if !out.contains(&(d.kind, d.id)) {
                    out.push((d.kind, d.id));
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TTL: Duration = Duration::from_secs(600);

    fn col(n: u128) -> CollectionId {
        CollectionId(uuid::Uuid::from_u128(n))
    }

    fn doc(kind: DocumentKind, n: u128) -> (DocumentKind, uuid::Uuid) {
        (kind, uuid::Uuid::from_u128(n))
    }

    #[test]
    fn a_box_report_counts_for_its_collection_until_it_expires_or_is_replaced() {
        let mut s = BoxLiveStore::default();
        let t0 = Instant::now();
        let song = doc(DocumentKind::Presentation, 7);
        let loop_ = doc(DocumentKind::MediaAsset, 8);
        assert!(s.note("box-1", BoxLive::new(col(1), &[song, loop_]), t0, TTL));
        assert_eq!(s.in_use(col(1), t0, TTL), vec![song, loop_]);
        // Another collection's documents are none of this one's.
        assert!(s.in_use(col(2), t0, TTL).is_empty());
        // Two boxes with the same document: once.
        assert!(s.note("box-2", BoxLive::new(col(1), &[song]), t0, TTL));
        let mut both = s.in_use(col(1), t0, TTL);
        both.sort_by_key(|d| d.1);
        assert_eq!(both, vec![song, loop_]);
        // A box that cleared its screens: its next report names nothing.
        assert!(s.note("box-1", BoxLive::new(col(1), &[]), t0, TTL));
        assert_eq!(s.in_use(col(1), t0, TTL), vec![song]);
        // Offline: once a box's report is the TTL old, it uses nothing.
        let later = t0 + TTL - Duration::from_secs(1);
        assert_eq!(s.in_use(col(1), later, TTL), vec![song]);
        assert!(s.in_use(col(1), t0 + TTL, TTL).is_empty());
        // Expired reports go when another box reports.
        assert!(s.note("box-3", BoxLive::new(col(3), &[]), t0 + TTL, TTL));
        assert_eq!(s.by_box.len(), 1);
    }

    #[test]
    fn a_report_is_bounded_and_takes_only_ids() {
        // Made by a box: repeats once, cut at the cap.
        let many: Vec<_> = (0..(MAX_DOCUMENTS as u128 + 10))
            .map(|n| doc(DocumentKind::MediaAsset, n))
            .collect();
        let mut with_repeats = many.clone();
        with_repeats.insert(1, many[0]);
        let r = BoxLive::new(col(1), &with_repeats);
        assert_eq!(r.documents.len(), MAX_DOCUMENTS);
        assert_eq!(r.documents[1].id, many[1].1);
        // Sent over the cap (not by this build): not taken, the box's last report kept.
        let mut s = BoxLiveStore::default();
        let t0 = Instant::now();
        assert!(s.note("box-1", BoxLive::new(col(1), &many[..1]), t0, TTL));
        let over = BoxLive {
            collection: col(1),
            documents: many
                .iter()
                .map(|&(kind, id)| LiveDocument { kind, id })
                .collect(),
        };
        assert!(!s.note("box-1", over, t0, TTL));
        assert_eq!(s.in_use(col(1), t0, TTL), vec![many[0]]);
        // Only ids parse; the wire form is camelCase.
        let ok: BoxLive = serde_json::from_value(serde_json::json!({
            "collection": col(1),
            "documents": [{"kind": "playlistNode", "id": uuid::Uuid::from_u128(5)}]
        }))
        .unwrap();
        assert_eq!(
            ok.documents,
            [LiveDocument {
                kind: DocumentKind::PlaylistNode,
                id: uuid::Uuid::from_u128(5)
            }]
        );
        for bad in [
            serde_json::json!({"collection": col(1), "documents": [{"kind": "presentation", "id": "../../etc"}]}),
            serde_json::json!({"collection": "not-an-id", "documents": []}),
            serde_json::json!({"collection": col(1), "documents": [{"kind": "presentation"}]}),
        ] {
            assert!(
                serde_json::from_value::<BoxLive>(bad.clone()).is_err(),
                "{bad}"
            );
        }
        // A kind of a newer build reads as `unknown` (the model's rule): it matches no document.
        let newer: BoxLive = serde_json::from_value(serde_json::json!({
            "collection": col(1),
            "documents": [{"kind": "somethingNew", "id": uuid::Uuid::from_u128(5)}]
        }))
        .unwrap();
        assert_eq!(newer.documents[0].kind, DocumentKind::Unknown);
    }
}
