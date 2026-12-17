//! The Codex on this machine's own link (`docs/REMOTE-ACCESS-PLAN.md`, L3b): where this server
//! is a machine of another server's site (a show box), its IDN Node (hosted here, on the site's
//! link once the site's server enrolled it: [`super::site_presence`]) offers the link service
//! [`protocol::LINK_CODEX_SERVICE`]. A stream the site's server opens there is the site's
//! Codex's (its pushes); one another machine opens through a relayed site service is that
//! machine's (a box showing this box's own Codex). Each is one request, framed
//! ([`vesper_codex::link_stream`]), answered by the handler this box's channel has
//! ([`vesper_codex::mirror::Mirror::link_handler`]).
//!
//! Offered again every [`OFFER_EVERY`] (the Node's link starts after the Node, and a Node
//! started again forgets it); a server without a Node of its own offers nothing. The Codex's
//! media library over the site's link is brought in line at the same rounds
//! ([`vesper_codex::link_library::apply`]).

use crate::Shared;
use idn_open_protocol::channel::Peer;
use std::sync::{Arc, Weak};
use std::time::Duration;

/// How often the service is offered again.
pub const OFFER_EVERY: Duration = Duration::from_secs(60);

/// Who a stream to this box's [`protocol::LINK_CODEX_SERVICE`] is from: the machine that opened
/// it through a relayed site service (`from`), else the site's server, which stands for the
/// site's Codex this box follows (`site_codex`; none found yet: nobody, the stream is dropped).
pub fn peer_of(from: Option<(String, String)>, site_codex: Option<String>) -> Option<Peer> {
    match from {
        Some((fingerprint, name)) => Some(Peer {
            fingerprint,
            name,
            kind: vesper_codex::link_stream::LINK_PEER_KIND.into(),
        }),
        None => site_codex.map(|fingerprint| Peer {
            fingerprint,
            name: "the site's Codex".into(),
            kind: vesper_codex::link_stream::LINK_PEER_KIND.into(),
        }),
    }
}

/// Offers the service now and every [`OFFER_EVERY`] while the server runs.
pub fn start(sh: &Arc<Shared>) {
    let weak = Arc::downgrade(sh);
    let rt = tokio::runtime::Handle::current();
    tokio::spawn(async move {
        let mut said = false;
        loop {
            let Some(sh) = weak.upgrade() else { return };
            if sh.codex_link.stopping() {
                return;
            }
            let handler = handler(Arc::downgrade(&sh), rt.clone());
            let s = sh.clone();
            let offered = tokio::task::spawn_blocking(move || {
                // The Codex's media library over the site's link (the site's server: whose it
                // is; a box showing its own: its library on its Node's link).
                crate::codex::link_library::apply(&s);
                s.mosaic.serve_link(protocol::LINK_CODEX_SERVICE, handler)
            })
            .await
            .unwrap_or_else(|e| Err(e.to_string()));
            match offered {
                Ok(()) if !said => {
                    said = true;
                    tracing::info!("Codex: offered on this machine's link");
                }
                Ok(()) => {}
                Err(e) => tracing::debug!("Codex: not offered on this machine's link: {e}"),
            }
            drop(sh);
            tokio::time::sleep(OFFER_EVERY).await;
        }
    });
}

/// The handler for the streams the site opens to this machine's service (tests give it to a
/// Node of their own).
pub fn handler(
    weak: Weak<Shared>,
    rt: tokio::runtime::Handle,
) -> Arc<dyn Fn(vesper_idn_host::LinkIncoming) + Send + Sync> {
    Arc::new(move |inc: vesper_idn_host::LinkIncoming| {
        let Some(sh) = weak.upgrade() else { return };
        let mirror = sh.mirror.clone();
        let Some(from) = peer_of(inc.from_machine(), mirror.site_codex()) else {
            tracing::debug!("Codex over the link: a stream before the site's Codex is known");
            return;
        };
        let on = rt.clone();
        rt.spawn(async move {
            let machine = from.fingerprint.clone();
            if let Err(e) = vesper_codex::link_stream::serve(
                Box::pin(inc.stream),
                from,
                mirror.link_handler(),
                on,
            )
            .await
            {
                tracing::debug!(%machine, "the Codex over this machine's link: {e}");
            }
        });
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn who_a_stream_is_from() {
        let fp = "ab".repeat(32);
        let p = peer_of(Some((fp.clone(), "Foyer".into())), Some("cd".repeat(32))).unwrap();
        assert_eq!(p.fingerprint, fp, "a relayed stream is its opener's");
        assert_eq!(p.name, "Foyer");
        let p = peer_of(None, Some("cd".repeat(32))).unwrap();
        assert_eq!(
            p.fingerprint,
            "cd".repeat(32),
            "the site's server is the site's Codex"
        );
        assert!(peer_of(None, None).is_none(), "no Codex known: nobody");
    }
}
