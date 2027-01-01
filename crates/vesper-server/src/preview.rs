//! Live screen previews over the WebSocket.
//!
//! A client sends `subscribePreview {screen, fps, width}`; the server then pushes binary frames
//! ([`protocol::PreviewFrameHeader`] + JPEG) of that screen at most `fps` times per second
//! (capped at [`protocol::MAX_PREVIEW_FPS`]) and only when the picture changed (plus once right
//! away). Nothing is encoded while nobody is subscribed. The display encodes them
//! ([`crate::pictures`]).

use crate::Shared;
use crate::wire::{Ask, Preview};
use axum::body::Bytes;
use model::ScreenId;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;

/// Runs one subscription until the receiver of `out` goes away or the screen does: asks for the
/// screen's picture at `fps` and sends a message whenever it changed. `out` should be a small
/// channel: when the client is slow, frames are dropped rather than queued.
pub async fn run_subscription(
    shared: Arc<Shared>,
    screen: ScreenId,
    fps: f64,
    width: u32,
    out: mpsc::Sender<Bytes>,
) {
    let fps = fps.clamp(0.2, protocol::MAX_PREVIEW_FPS);
    let mut tick = tokio::time::interval(Duration::from_secs_f64(1.0 / fps));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut seen = None;
    loop {
        tick.tick().await;
        if out.is_closed() {
            break;
        }
        if shared.display.is_off() {
            // (There are pictures again once Screens is turned on.)
            tokio::time::sleep(Duration::from_secs(1)).await;
            continue;
        }
        if !shared.display.has_screen(screen) {
            break;
        }
        let ask = Ask::Preview {
            screen,
            width,
            seen,
        };
        match shared.display.ask::<Option<Preview>>(ask).await {
            Ok(None) => {}
            // A full channel (slow client) drops this frame; it is asked for again at the next
            // tick, so the client always ends up with the newest picture.
            Ok(Some(p)) => match out.try_send(Bytes::from(p.message.0)) {
                Ok(()) => seen = Some(p.stamp),
                Err(mpsc::error::TrySendError::Full(_)) => {}
                Err(mpsc::error::TrySendError::Closed(_)) => break,
            },
            Err(e) => {
                tracing::warn!(%screen, "no preview: {e}");
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
        }
    }
}
