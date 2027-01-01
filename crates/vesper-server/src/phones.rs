//! The site's phones as the whole server has them (README, "The site's phones"): who they are
//! is the site's ([`crate::site`], `phones`), what they are given now the sound desk's
//! ([`DeskLink::phones`]). The routes are in `api/phones.rs`.

use crate::cantor::voice::PhoneOnDesk;
use crate::{Shared, cantor};
use protocol::{Phone, SitePart};
use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::watch;

/// How often what the desk gives the phones, and who is connected, is looked at.
const LOOK: Duration = Duration::from_secs(1);

/// The phones, with what the desk gives each. Blocking.
pub fn all(sh: &Shared) -> Vec<Phone> {
    let desk = sh.cantor.phones();
    sh.site
        .phones()
        .into_iter()
        .map(|p| with_desk(p, desk.as_deref()))
        .collect()
}

/// `p` with its part of what the desk said (`None`: the desk doesn't run).
fn with_desk(mut p: Phone, desk: Option<&[PhoneOnDesk]>) -> Phone {
    let Some(desk) = desk else { return p };
    let on = desk.iter().find(|d| d.id == p.id);
    p.connected = on.is_some_and(|d| d.connected);
    p.mixes = Some(on.map(|d| d.mixes.clone()).unwrap_or_default());
    p.packs = Some(on.map(|d| d.packs.clone()).unwrap_or_default());
    p
}

/// The phones connected.
fn connected(desk: Option<&[PhoneOnDesk]>) -> BTreeSet<String> {
    desk.unwrap_or_default()
        .iter()
        .filter(|d| d.connected)
        .map(|d| d.id.clone())
        .collect()
}

/// While the server runs: the apps hear of a phone that connects, leaves or is given another
/// mix (`siteChanged phones`), and it was last seen then. A desk in this process follows the
/// site's phones from here on.
pub fn start(sh: &Arc<Shared>, mut stop: watch::Receiver<bool>) {
    if let Some(c) = sh.cantor.here() {
        cantor::voice::start(c, sh.site.phones_watch(), stop.clone());
    }
    let weak = Arc::downgrade(sh);
    tokio::spawn(async move {
        let mut before: Option<Vec<PhoneOnDesk>> = None;
        loop {
            tokio::select! {
                _ = tokio::time::sleep(LOOK) => {}
                _ = stop.wait_for(|s| *s) => return,
            }
            let Some(sh) = weak.upgrade() else { return };
            let old = before.take();
            let look = move || {
                let now = sh.cantor.phones();
                if now != old {
                    let (was, is) = (connected(old.as_deref()), connected(now.as_deref()));
                    if was != is {
                        sh.site.phones_seen(&was.union(&is).cloned().collect());
                    }
                    sh.site.changed([SitePart::Phones]);
                }
                now
            };
            before = tokio::task::spawn_blocking(look).await.unwrap_or_default();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use protocol::PhoneMix;

    #[test]
    fn a_phones_mixes_are_unknown_without_the_desk_and_none_with_it() {
        let phone = || Phone {
            id: "aaa".into(),
            ..Phone::default()
        };
        let p = with_desk(phone(), None);
        assert_eq!((p.connected, p.mixes), (false, None));
        let p = with_desk(phone(), Some(&[]));
        assert_eq!((p.connected, p.mixes), (false, Some(Vec::new())));
        let mix = PhoneMix {
            mix: "drums".into(),
            name: "Drums".into(),
        };
        let on = PhoneOnDesk {
            id: "aaa".into(),
            mixes: vec![mix.clone()],
            packs: Vec::new(),
            connected: true,
        };
        let p = with_desk(phone(), Some(std::slice::from_ref(&on)));
        assert_eq!((p.connected, p.mixes), (true, Some(vec![mix])));
        assert_eq!(connected(Some(&[on])), BTreeSet::from(["aaa".to_string()]));
    }
}
