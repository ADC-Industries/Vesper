//! Vesper Cantor's desk on this server: what the desk (`crates/vesper-desk`, [`crate::cantor`])
//! needs of it ([`Host`]), and the show's cues for its automatic markers. Its routes, and who
//! may use them, are in `api/cantor.rs`.

use crate::cantor::markers::ShowCue;
use crate::cantor::{
    Discovery, Host, LibraryItem, MEMBER_DIR, MEMBER_NAME, PhoneSite, ProgramSound, SiteToken,
    SoundBlock, VoiceAdmin, alerts,
};
use crate::{Shared, live_sources};
use idn_library::server::LibraryServer;
use idn_open_protocol::trust::Enrollment;
use idn_site_manager::typed::TokenAud;
use protocol::{ApiError, CantorStatus, ErrorCode, NoticeLevel, ServerMessage};
use serde_json::json;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Weak};
use std::time::Duration;
use vesper_codex::member::OwnMembership;

/// This server as Cantor's desk sees it.
pub struct DeskHost {
    server: Weak<Shared>,
    data: PathBuf,
    /// The desk's own membership of this server's site ([`MEMBER_DIR`]).
    member: OwnMembership,
}

impl DeskHost {
    /// `data`: the data folder.
    pub fn new(server: &Arc<Shared>, data: &Path) -> DeskHost {
        DeskHost {
            server: Arc::downgrade(server),
            data: data.to_path_buf(),
            member: OwnMembership::named(data, MEMBER_DIR, MEMBER_NAME),
        }
    }

    /// The Codex's media library, while this box hosts the Codex and it is open.
    fn library(&self) -> Option<Arc<LibraryServer>> {
        let sh = self.server.upgrade()?;
        if sh.codex_is_host() {
            sh.library.server()
        } else {
            None
        }
    }

    fn open_library(&self) -> Result<Arc<LibraryServer>, String> {
        self.library()
            .ok_or_else(|| "the media library isn't open on this server".into())
    }
}

/// A tap of Vesper's program audio bus.
struct Tap(audio::TapReceiver);

impl ProgramSound for Tap {
    fn next(&mut self, timeout: Duration, block: &mut SoundBlock) -> bool {
        let Some(b) = self.0.recv_timeout(timeout) else {
            return false;
        };
        block.rate = media::AUDIO_RATE;
        block.left.clear();
        block.right.clear();
        if b.channels > 0 {
            for frame in b.data.chunks_exact(b.channels) {
                block.left.push(frame[0]);
                block.right.push(*frame.get(1).unwrap_or(&frame[0]));
            }
        }
        self.0.recycle(b);
        !block.left.is_empty()
    }
}

impl Host for DeskHost {
    fn discovery(&self) -> Discovery {
        let Some(sh) = self.server.upgrade() else {
            return Discovery::default();
        };
        Discovery {
            mdns: sh.mdns_on.load(Ordering::Relaxed),
            server: live_sources::discovery_server(&sh),
            node: sh.mosaic.machine_node(),
            node_awaited: sh.mosaic.node_awaited(),
        }
    }

    fn program_sound(&self) -> Option<Box<dyn ProgramSound>> {
        let sh = self.server.upgrade()?;
        Some(Box::new(Tap(sh.sound.engine.tap())))
    }

    fn status_changed(&self, cantor: CantorStatus) {
        if let Some(sh) = self.server.upgrade() {
            let _ = sh
                .events
                .send(Arc::new(ServerMessage::CantorChanged { cantor }));
        }
    }

    fn notice(&self, message: Option<String>) {
        let Some(sh) = self.server.upgrade() else {
            return;
        };
        let key = alerts::NOTICE_KEY;
        match message {
            Some(m) => sh.notice_keyed(NoticeLevel::Error, m, Some(key.to_string())),
            None => sh.drop_notice(key),
        }
    }

    fn follow_membership(&self, on: bool) {
        let Some(sh) = self.server.upgrade() else {
            return;
        };
        self.member.follow(&sh.site, on);
        if let Some(fp) = self.member.fingerprint() {
            sh.site.note_own_service(&fp);
        }
    }

    fn leave_membership(&self) {
        self.member.stop();
    }

    fn membership(&self) -> Option<Arc<Enrollment>> {
        self.member.enrollment()
    }

    fn voice_admin(&self) -> Option<VoiceAdmin> {
        let (base, key) = self.server.upgrade()?.site.voice_admin()?;
        Some(VoiceAdmin { base, key })
    }

    fn phone_site(&self) -> Option<PhoneSite> {
        let h = self.server.upgrade()?.site.handle()?;
        let a = h.authority();
        Some(PhoneSite {
            voice: h.voice_info().unwrap_or(json!({"enabled": false})),
            ca_pem: a.ca_pem(),
            ca_fingerprint: a.ca_fingerprint(),
        })
    }

    fn issue_token(
        &self,
        user: &str,
        engine: &str,
        scope: &str,
        life: Duration,
    ) -> Result<SiteToken, ApiError> {
        let gone = |e: String| ApiError::new(ErrorCode::Unavailable, format!("no token: {e}"));
        let h = self
            .server
            .upgrade()
            .and_then(|sh| sh.site.handle())
            .ok_or_else(|| gone("this server's Site Manager isn't running".into()))?;
        let aud = TokenAud {
            engine: engine.into(),
            machine: None,
        };
        let v = h
            .issue_token(user, &aud, scope, Some(life))
            .map_err(|e| gone(e.to_string()))?;
        let token = v["token"].as_str().unwrap_or_default().to_string();
        if token.is_empty() {
            return Err(ApiError::new(ErrorCode::Internal, "no token"));
        }
        Ok(SiteToken {
            token,
            expires_ms: v["exp"].as_u64().unwrap_or(0) * 1000,
        })
    }

    fn withdraw_tokens(&self, user: &str) -> Result<(), String> {
        // (No Site Manager here now: no token of it to end.)
        match self.server.upgrade().and_then(|sh| sh.site.handle()) {
            Some(h) => h
                .withdraw_tokens(user)
                .map(|_| ())
                .map_err(|e| e.to_string()),
            None => Ok(()),
        }
    }

    fn library_root(&self) -> Option<PathBuf> {
        let sh = self.server.upgrade()?;
        (sh.codex_is_host() && sh.library.is_open())
            .then(|| vesper_codex::Layout::new(&self.data).library())
    }

    fn library_items(&self, paths: &[String]) -> Option<Vec<Option<LibraryItem>>> {
        let lib = self.library()?;
        let item = |path: &String| {
            let id = lib.id_of(path)?;
            let title = lib
                .item(&id)
                .map(|i| i.title)
                .filter(|t| !t.trim().is_empty());
            Some(LibraryItem { id, title })
        };
        Some(paths.iter().map(item).collect())
    }

    fn library_rescan(&self) -> bool {
        self.library().is_some_and(|l| l.rescan())
    }

    fn library_set_title(&self, id: &str, title: &str) -> Result<(), String> {
        let lib = self.open_library()?;
        let tags = lib.item(id).map(|i| i.tags).unwrap_or_default();
        lib.set_info(id, title, &tags)
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    fn library_delete(&self, id: &str, by: &str) -> Result<(), String> {
        self.open_library()?
            .delete(id, by, None)
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
}

/// The show cue for a presentation that went live on the slide layer: its title and kind, and
/// the header above the playlist item it came from. `None`: the presentation isn't there.
pub fn cue_of(
    data: &crate::data::ShowData,
    presentation: model::PresentationId,
    playlist: Option<&protocol::PlaylistContext>,
) -> Option<ShowCue> {
    let p = data.content.presentation(presentation)?;
    let kind = match p.kind() {
        model::PresentationKind::Song => "song",
        model::PresentationKind::Scripture => "scripture",
        _ => "presentation",
    };
    let section = playlist.and_then(|ctx| {
        let items = crate::show::playlist_items(data, ctx.playlist).ok()?;
        header_above(items, ctx.item)
    });
    Some(ShowCue {
        presentation: presentation.0.to_string(),
        title: p.name.clone(),
        kind: kind.into(),
        item: playlist.map(|c| c.item.0.to_string()),
        section,
    })
}

/// The name of the header nearest above item `item` in a playlist's items (none: no header
/// above it, or a header with no name).
pub fn header_above(items: &[model::PlaylistItem], item: model::PlaylistItemId) -> Option<String> {
    let i = items.iter().position(|x| x.id == item)?;
    items[..i].iter().rev().find_map(|x| match &x.kind {
        model::PlaylistItemKind::Header { name, .. } => {
            Some(name.trim().to_string()).filter(|n| !n.is_empty())
        }
        _ => None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use model::{PlaylistItem, PlaylistItemKind};

    #[test]
    fn a_playlist_items_section_is_the_header_above_it() {
        let header = |n: &str| {
            PlaylistItem::new(PlaylistItemKind::Header {
                name: n.into(),
                color: None,
            })
        };
        let item = || PlaylistItem::new(PlaylistItemKind::Placeholder);
        let items = vec![
            item(),
            header("Worship"),
            item(),
            item(),
            header("  "),
            item(),
            header("Sermon"),
            item(),
        ];
        assert_eq!(header_above(&items, items[0].id), None);
        assert_eq!(
            header_above(&items, items[3].id).as_deref(),
            Some("Worship")
        );
        // A header with no name: the one above it counts.
        assert_eq!(
            header_above(&items, items[5].id).as_deref(),
            Some("Worship")
        );
        assert_eq!(header_above(&items, items[7].id).as_deref(), Some("Sermon"));
        assert_eq!(header_above(&items, model::PlaylistItemId::new()), None);
    }
}
