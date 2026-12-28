//! The display's end of its connection with control ([`vesper_show::wire`]).
//!
//! The display listens ([`vesper_programs::local`]: a Unix socket or loopback, with a key) and
//! control opens [`SHOW`], which becomes one [`local::talk`]: JSON lines both ways, in order.
//! One control at a time, the newest. While none is there the screens keep what they show;
//! one that comes hears how everything is now ([`In::Connected`]) and sends its state with
//! every document. Whether control is another part of this process or another process makes no
//! difference here.

use crate::display::{DisplaySide, In};
use axum::Router;
use axum::extract::Request;
use axum::routing::get;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use tokio::sync::mpsc::UnboundedReceiver;
use tokio::sync::{Mutex, watch};
use vesper_programs::local;
use vesper_show::wire::{FromDisplay, ToDisplay};

/// Where control opens the connection.
pub const SHOW: &str = "/show";

/// The routes of the display's listener. `said`: what [`DisplaySide::tell`] was given.
pub fn routes(side: Arc<DisplaySide>, said: UnboundedReceiver<FromDisplay>) -> Router {
    let said = Arc::new(Mutex::new(said));
    let newest = Arc::new(watch::channel(0_u64).0);
    let lent = crate::lent::routes(side.clone());
    lent.route(
        SHOW,
        get(async move |req: Request| {
            local::stream(req, move |s| async move {
                let mut mine = 0;
                newest.send_modify(|n| {
                    *n += 1;
                    mine = *n;
                });
                let mut other = newest.subscribe();
                // (Once the one before has let go.)
                let mut said = said.lock().await;
                // What was still on its way to that one is out of date by now.
                let mut left = Vec::new();
                while let Ok(m) = said.try_recv() {
                    left.push(m);
                }
                side.connected.store(true, Ordering::Release);
                left.into_iter().filter(keeps).for_each(|m| side.tell(m));
                let to = side.inbox.clone();
                let _ = to.send(In::Connected);
                let talked = local::talk(s, &mut said, |m: ToDisplay| to.send(In::Told(m)).is_ok());
                let why = tokio::select! {
                    why = talked => why,
                    _ = other.wait_for(|n| *n != mine) => "another control came".to_owned(),
                };
                side.connected.store(false, Ordering::Release);
                side.tell_passes.store(false, Ordering::Relaxed);
                tracing::debug!("control's connection ended: {why}");
            })
        }),
    )
}

/// Worth telling later to whoever is control then.
pub(crate) fn keeps(m: &FromDisplay) -> bool {
    matches!(m, FromDisplay::Notice { .. } | FromDisplay::Report(_))
}
