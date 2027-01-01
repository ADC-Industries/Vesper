//! In-ear packs (protocol `packs`): a musician sets the mix of a normal radio pack, one of the
//! desk's aux buses, on the server's mix page in a phone's or tablet's browser.
//!
//! - **Which aux buses are packs** operators say ([`super::commands::PACKS`]), and which of
//!   them a device of the site may set ([`super::voice::Given::packs`]).
//! - **The device's socket** ([`connection`], `GET /desk/phones/{id}/packs`; the server lets
//!   only that device's own credential to it) shows one pack and takes that pack's levels.
//!   It never takes a desk command: each [`PackAsk`] is checked against what the device was
//!   given at that moment and becomes `send` and `bus` commands made here ([`moves`]), which
//!   run as anybody's do ([`Cantor::run_one`]). The bus's EQ and limiter aren't reachable.
//! - **What it was given, taken back**, ends at the next look (a tenth of a second): the pack
//!   is gone from the page. A device archived or removed loses the socket.

use super::Cantor;
use crate::lock;
use axum::extract::ws::{Message, WebSocket};
use futures_util::{SinkExt, StreamExt};
use idn_mixer::Settings;
use protocol::{
    ApiError, CantorCommand, ErrorCode, PACK_MAX_DB, PACK_METERS_PER_SECOND, PACK_OFF_DB, PackAsk,
    PackChannel, PackMeters, PackMix, PackSays, PackState, PhonePack, PhoneState,
};
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::time::MissedTickBehavior;
use vesper_core::passed::{Keep, Open, Turn};

/// The state is looked at again this often, whether the desk says it changed or not.
const LOOK: Duration = Duration::from_secs(1);

/// The largest message a device sends: every channel changed at once is far smaller.
pub const ASK_MAX: usize = 32 << 10;

/// Aux bus `bus`'s name on the desk.
fn bus_name(s: &Settings, bus: u16) -> String {
    (usize::from(bus).checked_sub(1).and_then(|i| s.aux.get(i)))
        .map(|b| b.name.trim())
        .filter(|n| !n.is_empty())
        .map_or_else(|| format!("Aux {bus}"), str::to_string)
}

/// Pack `bus`'s mix, and per channel whether its send is taken before the channel's fader.
/// `parked`: whether channel N (from 0) is off the desk; `skip`: channels left out (from 1).
fn mix_of(
    s: &Settings,
    bus: u16,
    parked: impl Fn(usize) -> bool,
    skip: &[usize],
) -> Option<(PackMix, Vec<bool>)> {
    let at = usize::from(bus).checked_sub(1)?;
    let b = s.aux.get(at)?;
    let mut channels = Vec::new();
    let mut pre = Vec::new();
    for (i, c) in s.channels.iter().enumerate() {
        // (A linked pair's second plays its first's settings.)
        let second = i % 2 == 1 && s.channels[i - 1].link;
        let Some(send) = c.sends.get(at) else {
            continue;
        };
        if second || parked(i) || skip.contains(&(i + 1)) {
            continue;
        }
        let name = c.name.trim();
        channels.push(PackChannel {
            n: i as u16 + 1,
            name: if name.is_empty() {
                format!("Ch {}", i + 1)
            } else {
                name.to_string()
            },
            on: send.on,
            level: send.level,
            pan: (b.stereo && !c.link).then(|| send.pan.unwrap_or(c.pan)),
        });
        // (A send with a place of its own on the strip is before the fader wherever that is.)
        pre.push(send.tap.is_some() || send.pre.unwrap_or(b.pre));
    }
    let mix = PackMix {
        bus,
        name: bus_name(s, bus),
        stereo: b.stereo,
        level: b.fader,
        mute: b.mute,
        channels,
    };
    Some((mix, pre))
}

/// The desk commands for what a device asks of `mix`, which it may set: that bus's sends and
/// its master, nothing else (`400`: something that isn't in it).
fn moves(mix: &PackMix, ask: &PackAsk) -> Result<Vec<CantorCommand>, ApiError> {
    let bad = |why: String| ApiError::invalid("channels", why);
    let level = |v: f32| {
        if v.is_finite() {
            Ok(v.clamp(PACK_OFF_DB, PACK_MAX_DB))
        } else {
            Err(ApiError::invalid("level", "a level is a number of dB"))
        }
    };
    if ask.channels.len() > mix.channels.len() {
        return Err(bad("more channels than the pack has".into()));
    }
    let mut out = Vec::new();
    for want in &ask.channels {
        let c = (mix.channels.iter().find(|c| c.n == want.n))
            .ok_or_else(|| bad(format!("channel {} isn't one to set here", want.n)))?;
        let mut body = json!({"n": c.n, "bus": mix.bus});
        if let Some(on) = want.on {
            body["on"] = json!(on);
        }
        if let Some(l) = want.level {
            body["level"] = json!(level(l)?);
        }
        if let Some(p) = want.pan {
            if c.pan.is_none() || !p.is_finite() {
                return Err(bad(format!(
                    "{} has no left and right in this pack",
                    c.name
                )));
            }
            body["pan"] = json!(p.clamp(-1.0, 1.0));
        }
        out.push(CantorCommand {
            cmd: "send".into(),
            body,
        });
    }
    if ask.level.is_some() || ask.mute.is_some() {
        let mut body = json!({"bus": mix.bus});
        if let Some(l) = ask.level {
            body["fader"] = json!(level(l)?);
        }
        if let Some(m) = ask.mute {
            body["mute"] = json!(m);
        }
        out.push(CantorCommand {
            cmd: "bus".into(),
            body,
        });
    }
    Ok(out)
}

/// `v` as a meter says it (`None`: no sound).
fn db(v: f32) -> Option<f32> {
    v.is_finite().then(|| (v * 10.0).round() / 10.0)
}

impl Cantor {
    /// The packs of `s` operators marked, in the desk's order.
    pub(super) fn packs_on(&self, s: &Settings) -> Vec<PhonePack> {
        let marked = lock(&self.inner).doc.packs.clone();
        (marked.into_iter())
            .filter(|b| usize::from(*b) <= s.aux.len())
            .map(|bus| PhonePack {
                bus,
                name: bus_name(s, bus),
            })
            .collect()
    }

    /// The packs device `id` may set.
    pub(super) fn packs_of(&self, s: &Settings, id: &str) -> Vec<PhonePack> {
        let given = lock(&self.inner).doc.voice.given(id).packs;
        let mut all = self.packs_on(s);
        all.retain(|p| given.contains(&p.bus));
        all
    }

    /// What device `id` has on its page, with pack `want` open if it may set it; and per
    /// channel of the open one whether it is taken before the fader. `None`: it is no paired
    /// device of the site any more.
    fn pack_state(&self, id: &str, want: Option<u16>) -> Option<(PackState, Vec<bool>)> {
        let Some(phones) = self.host().phones() else {
            // (This program hasn't heard of the site's phones yet.)
            return Some(Default::default());
        };
        let phone = phones
            .into_iter()
            .find(|p| p.id == id && p.state == PhoneState::Active)?;
        let mut state = PackState {
            name: phone.name,
            ..PackState::default()
        };
        let Some(desk) = lock(&self.inner).desk.clone() else {
            return Some((state, Vec::new()));
        };
        let s = desk.console.settings();
        state.running = true;
        state.packs = self.packs_of(&s, id);
        let open = (state.packs.iter())
            .find(|p| Some(p.bus) == want)
            .or(state.packs.first())
            .map(|p| p.bus);
        let mut pre = Vec::new();
        if let Some(bus) = open {
            // (With automatic parking the desk's state says which are parked.)
            let active = if s.auto_park {
                desk.console.state()["active"].take()
            } else {
                Value::Null
            };
            let parked =
                |i: usize| s.channels[i].shown == Some(false) || active[i].as_bool() == Some(false);
            // The talkback channels are how the desk talks to the musicians.
            let phones_channel = lock(&self.inner).doc.voice.desk_channel;
            let skip = [s.talkback.channel, phones_channel.map_or(0, usize::from)];
            if let Some((mix, p)) = mix_of(&s, bus, parked, &skip) {
                state.mix = Some(mix);
                pre = p;
            }
        }
        Some((state, pre))
    }

    /// Does what device `id` asks for, as far as it may now.
    fn pack_ask(&self, id: &str, ask: &PackAsk) -> Result<(), ApiError> {
        let mix = self
            .pack_state(id, Some(ask.bus))
            .and_then(|(s, _)| s.mix)
            .filter(|m| m.bus == ask.bus)
            .ok_or_else(|| {
                ApiError::new(
                    ErrorCode::Forbidden,
                    "that isn't one of this device's in-ear packs",
                )
            })?;
        let cmds = moves(&mix, ask)?;
        if cmds.is_empty() {
            return Ok(());
        }
        let desk = self.desk()?;
        if desk.console.locked() {
            return Err(ApiError::new(
                ErrorCode::Conflict,
                "the sound desk is locked now",
            ));
        }
        let mut refused = None;
        for c in &cmds {
            if let Err(e) = self.run_one(&desk, c) {
                refused.get_or_insert(e);
            }
        }
        drop(desk);
        self.publish();
        refused.map_or(Ok(()), Err)
    }

    /// The meters of open pack `mix` (`None`: the desk doesn't run). `pre`: see [`mix_of`].
    fn pack_meters(&self, mix: &PackMix, pre: &[bool]) -> Option<PackMeters> {
        let desk = lock(&self.inner).desk.clone()?;
        let m = desk.console.meters_view();
        drop(desk);
        // The buses' own channels: main's two, then each aux's two.
        let left = 2 * usize::from(mix.bus);
        let side = |i: usize| m.outputs.get(i).map(|o| o.peak);
        let level = side(left)
            .into_iter()
            .chain(side(left + 1))
            .fold(f32::NEG_INFINITY, f32::max);
        let channels = (mix.channels.iter().zip(pre))
            .map(|(c, pre)| {
                let ch = m.channels.get(usize::from(c.n) - 1)?;
                if !c.on || c.level <= PACK_OFF_DB {
                    return None;
                }
                let at = if *pre { ch.input.peak } else { ch.output.peak };
                db(at + c.level)
            })
            .collect();
        Some(PackMeters {
            bus: mix.bus,
            level: db(level),
            channels,
        })
    }

    /// The apps read the devices again: one opened its page or left it.
    fn mix_pages_changed(&self) {
        lock(&self.inner).config += 1;
        self.publish();
    }

    /// Whether device `id` has the mix page open.
    pub(super) fn has_mix_page(&self, id: &str) -> bool {
        lock(&self.mix_pages).contains_key(id)
    }
}

/// A device's page is open (counted: it may be open twice) until this is dropped.
struct Here {
    cantor: Arc<Cantor>,
    id: String,
}

impl Here {
    fn new(cantor: Arc<Cantor>, id: &str) -> Here {
        *lock(&cantor.mix_pages).entry(id.to_string()).or_default() += 1;
        cantor.mix_pages_changed();
        Here {
            cantor,
            id: id.to_string(),
        }
    }
}

impl Drop for Here {
    fn drop(&mut self) {
        {
            let mut all = lock(&self.cantor.mix_pages);
            if let Some(n) = all.get_mut(&self.id) {
                *n -= 1;
                if *n == 0 {
                    all.remove(&self.id);
                }
            }
        }
        self.cantor.mix_pages_changed();
    }
}

/// One open mix page, as the desk keeps it.
struct Page {
    here: Here,
    /// The pack asked for last.
    want: Option<u16>,
    /// The highest [`PackAsk::seq`] done.
    done: u32,
    /// The desk's and Vesper's settings' versions the state was made at.
    mark: Option<(u64, u64)>,
    looked: Instant,
    sent: Option<PackState>,
    pre: Vec<bool>,
}

impl Page {
    fn new(cantor: Arc<Cantor>, id: &str) -> Page {
        Page {
            here: Here::new(cantor, id),
            want: None,
            done: 0,
            mark: None,
            looked: Instant::now(),
            sent: None,
            pre: Vec::new(),
        }
    }

    /// What the page is to hear now; `None`: its device is no longer one of the site's.
    /// Blocking.
    fn look(&mut self) -> Option<Vec<PackSays>> {
        let c = &self.here.cantor;
        let mark = Some((c.desk_version(), lock(&c.inner).config));
        let mut says = Vec::new();
        if self.mark != mark || self.looked.elapsed() >= LOOK {
            (self.mark, self.looked) = (mark, Instant::now());
            let (mut state, pre) = c.pack_state(&self.here.id, self.want)?;
            state.done = self.done;
            self.pre = pre;
            // (Said again without a pack: a page that hears nothing takes the line for dead.)
            if state.mix.is_none() || self.sent.as_ref() != Some(&state) {
                says.push(PackSays::State(state.clone()));
                self.sent = Some(state);
            }
        }
        let mix = self.sent.as_ref().and_then(|s| s.mix.as_ref());
        if let Some(m) = mix.and_then(|m| c.pack_meters(m, &self.pre)) {
            says.push(PackSays::Meters(m));
        }
        Some(says)
    }

    /// Does what the page's message `text` asks for; why not, if it can't. Blocking.
    fn ask(&mut self, text: &str) -> Option<PackSays> {
        // (What holds then is said at the next look.)
        self.mark = None;
        let r = serde_json::from_str::<PackAsk>(text)
            .map_err(|e| ApiError::new(ErrorCode::BadRequest, format!("not understood: {e}")))
            .and_then(|ask| {
                self.want = Some(ask.bus);
                self.done = self.done.max(ask.seq);
                self.here.cantor.pack_ask(&self.here.id, &ask)
            });
        r.err().map(|e| PackSays::Refused { message: e.message })
    }
}

/// Runs `f` on `page` off the async threads.
async fn on<T: Send + 'static>(
    mut page: Page,
    f: impl FnOnce(&mut Page) -> T + Send + 'static,
) -> Option<(Page, T)> {
    tokio::task::spawn_blocking(move || {
        let r = f(&mut page);
        (page, r)
    })
    .await
    .ok()
}

/// Device `id`'s mix page, on `socket` until either ends it.
pub async fn connection(cantor: Arc<Cantor>, id: String, socket: WebSocket, open: Open) {
    let (mut sink, mut stream) = socket.split();
    let mut k = Keep::new("mix page", open);
    let mut tick = tokio::time::interval(Duration::from_millis(
        1000 / u64::from(PACK_METERS_PER_SECOND),
    ));
    tick.set_missed_tick_behavior(MissedTickBehavior::Skip);
    if k.stopped() {
        return;
    }
    let mut page = Page::new(cantor.clone(), &id);
    // One paired just now: heard of here before it is looked for.
    let _ = tokio::task::spawn_blocking(move || cantor.hears_of(&id)).await;
    loop {
        let says = tokio::select! {
            _ = tick.tick() => {
                let Some((p, says)) = on(page, Page::look).await else { return };
                page = p;
                match says {
                    Some(says) => says,
                    None => {
                        k.act(Turn::Refused, &mut sink, &mut stream).await;
                        return;
                    }
                }
            }
            m = stream.next() => match m {
                Some(Ok(Message::Close(_))) | None | Some(Err(_)) => return,
                Some(Ok(Message::Text(t))) => {
                    k.heard();
                    let Some((p, no)) = on(page, move |p| p.ask(t.as_str())).await else { return };
                    page = p;
                    no.into_iter().collect()
                }
                Some(Ok(_)) => {
                    k.heard();
                    Vec::new()
                }
            },
            t = k.turn() => {
                if !k.act(t, &mut sink, &mut stream).await {
                    return;
                }
                Vec::new()
            }
        };
        for s in says {
            let text = serde_json::to_string(&s).unwrap_or_default();
            if sink.send(Message::Text(text.into())).await.is_err() {
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn desk() -> Settings {
        let mut s = Settings::default();
        s.aux[2].name = "Bass pack".into();
        s.aux[2].stereo = true;
        s.aux[2].pre = true;
        for (i, name) in ["Kick", "Bass", "Tracks L", "Tracks R", "", "Talk"]
            .into_iter()
            .enumerate()
        {
            s.channels[i].name = name.into();
        }
        s.channels[2].link = true;
        s.channels[1].sends[2].on = true;
        s.channels[1].sends[2].level = -6.0;
        s.channels[1].sends[2].pan = Some(0.5);
        s.channels[0].pan = -0.25;
        s.channels[0].sends[2].pre = Some(false);
        s
    }

    /// The first six channels, the sixth the talkback microphone's.
    fn mix(s: &Settings, bus: u16) -> (PackMix, Vec<bool>) {
        mix_of(s, bus, |i| i >= 6, &[6, 0]).unwrap()
    }

    #[test]
    fn a_pack_shows_the_channels_as_they_reach_it() {
        let (m, pre) = mix(&desk(), 3);
        assert_eq!((m.bus, m.name.as_str(), m.stereo), (3, "Bass pack", true));
        let names: Vec<(u16, &str)> = m.channels.iter().map(|c| (c.n, c.name.as_str())).collect();
        assert_eq!(
            names,
            [(1, "Kick"), (2, "Bass"), (3, "Tracks L"), (5, "Ch 5")]
        );
        assert_eq!(m.channels[0].pan, Some(-0.25), "as the channel's");
        assert_eq!(m.channels[2].pan, None, "a pair keeps its sides");
        let bass = &m.channels[1];
        assert_eq!((bass.on, bass.level, bass.pan), (true, -6.0, Some(0.5)));
        assert_eq!(pre, [false, true, true, true]);
        // A mono pack has no left and right.
        let (m, _) = mix(&desk(), 1);
        assert!(m.channels.iter().all(|c| c.pan.is_none()));
        assert!(mix_of(&desk(), 0, |_| false, &[]).is_none());
        assert!(mix_of(&desk(), 99, |_| false, &[]).is_none());
    }

    #[test]
    fn what_a_device_asks_becomes_that_buss_sends_and_master_only() {
        let (m, _) = mix(&desk(), 3);
        let ask = |v: Value| serde_json::from_value::<PackAsk>(v).unwrap();
        let of = |v: Value| -> Vec<Value> {
            (moves(&m, &ask(v)).unwrap().into_iter())
                .map(|c| json!([c.cmd, c.body]))
                .collect()
        };
        assert_eq!(of(json!({"bus": 3})), [] as [Value; 0], "only opened");
        assert_eq!(
            of(json!({"bus": 3, "level": 40, "mute": false,
                "channels": [{"n": 2, "level": -200, "pan": -2}, {"n": 1, "on": false}]})),
            [
                json!(["send", {"n": 2, "bus": 3, "level": -144.0, "pan": -1.0}]),
                json!(["send", {"n": 1, "bus": 3, "on": false}]),
                json!(["bus", {"bus": 3, "fader": 10.0, "mute": false}]),
            ]
        );
        // The talkback microphone, a pair's second, a parked one, a pair's place.
        for no in [
            json!([{"n": 6, "on": false}]),
            json!([{"n": 4, "on": false}]),
            json!([{"n": 9, "on": true}]),
            json!([{"n": 3, "pan": 0.5}]),
            json!([{"n": 1}, {"n": 1}, {"n": 1}, {"n": 1}, {"n": 1}]),
        ] {
            let a = ask(json!({"bus": 3, "channels": no}));
            assert!(moves(&m, &a).is_err(), "{a:?}");
        }
    }
}
