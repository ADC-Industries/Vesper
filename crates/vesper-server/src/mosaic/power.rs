//! Display power on the site's server (`docs/MOSAIC-DISPLAY-PLAN.md` §9 "Power"): each
//! Vesper Mosaic Display box keeps a weekly on/off schedule (in the site server's time zone;
//! none: always on), set for one box or a group of boxes at once, and manual commands for a
//! box or one of its screens that hold until the box's next scheduled change. Kept with the
//! box in `mosaic.json` (`power`); the 5 s poll sends a box what it should be when it differs
//! ([`Mosaic::sync_power`]), so a scheduled change reaches the box within a poll and a box that
//! restarted (on) is switched off again.
//!
//! The schedule maths ([`scheduled`], [`next_change`]) are pure: the caller passes the time
//! with its zone. A change at a time the clocks skip (spring forward) happens just after the
//! gap; one at a time that happens twice (fall back) happens the first time.

use super::client::{self, BoxApi};
use super::{Mosaic, StoredBox, api};
use crate::lock;
use crate::site::Site;
use chrono::{DateTime, Datelike, Duration, NaiveDate, NaiveDateTime, TimeZone};
use protocol::mosaic_box::{BoxCapability, BoxInfo};
use protocol::{
    ApiError, ErrorCode, MosaicPower, MosaicPowerEvent, MosaicPowerNext, MosaicPowerState,
    MosaicScreenPower, PostMosaicTv, PutMosaicPower,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Minutes in a day.
pub const DAY: u16 = 1440;
/// The most changes a schedule has.
pub const MAX_EVENTS: usize = 64;

/// A manual command: on or off until `until` (Unix seconds; `None`: until changed).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Manual {
    pub on: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<i64>,
}

impl Manual {
    fn holds(&self, now: i64) -> bool {
        self.until.is_none_or(|u| now < u)
    }
}

/// A box's power as kept (`StoredBox.power`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct StoredPower {
    /// The weekly schedule (empty: always on).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub schedule: Vec<MosaicPowerEvent>,
    /// A manual command for the whole box.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub manual: Option<Manual>,
    /// Manual commands for single screens, by number.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub screens: BTreeMap<u32, Manual>,
    /// The screens that use HDMI-CEC.
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub cec: BTreeSet<u32>,
    /// The HDMI-CEC device an admin chose for a screen that uses it (none: `auto`).
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub cec_device: BTreeMap<u32, String>,
}

impl StoredPower {
    /// What screen `n` should be at `now` (Unix seconds), the schedule saying `scheduled`:
    /// (on, held by the screen's own manual command).
    pub fn wanted(&self, n: u32, now: i64, scheduled: bool) -> (bool, bool) {
        if let Some(m) = self.screens.get(&n).filter(|m| m.holds(now)) {
            return (m.on, true);
        }
        (self.box_wanted(now, scheduled), false)
    }

    /// What the box should be at `now`: a manual command's, else the schedule's.
    pub fn box_wanted(&self, now: i64, scheduled: bool) -> bool {
        match self.manual.filter(|m| m.holds(now)) {
            Some(m) => m.on,
            None => scheduled,
        }
    }

    /// Drops the manual commands that ran out.
    pub fn tidy(&mut self, now: i64) {
        if self.manual.is_some_and(|m| !m.holds(now)) {
            self.manual = None;
        }
        self.screens.retain(|_, m| m.holds(now));
    }

    /// Screen `n`'s HDMI-CEC as the box is told it: (used, the device chosen; `None`: auto).
    pub fn cec_of(&self, n: u32) -> (bool, Option<String>) {
        let on = self.cec.contains(&n);
        (on, on.then(|| self.cec_device.get(&n).cloned()).flatten())
    }

    /// Sets screen `n`'s HDMI-CEC ([`protocol::parse_cec`]'s value).
    pub fn set_cec(&mut self, n: u32, cec: Option<Option<String>>) {
        match cec {
            None => {
                self.cec.remove(&n);
                self.cec_device.remove(&n);
            }
            Some(dev) => {
                self.cec.insert(n);
                match dev {
                    Some(d) => self.cec_device.insert(n, d),
                    None => self.cec_device.remove(&n),
                };
            }
        }
    }
}

/// The box's `power` command for screen `n`: on or off, and its HDMI-CEC with the device when
/// one was chosen.
pub fn screen_command(
    n: u32,
    on: bool,
    (cec, device): (bool, Option<String>),
) -> serde_json::Value {
    let mut body = serde_json::json!({"screen": n, "on": on, "cec": cec});
    if let Some(d) = device {
        body["cecDevice"] = serde_json::json!(d);
    }
    body
}

/// Monday = 0 … Sunday = 6.
fn weekday(d: NaiveDate) -> u8 {
    d.weekday().num_days_from_monday() as u8
}

/// The Unix second of local time `at` in `tz`: the first of a time that happens twice, just
/// after the gap for one the clocks skip.
fn instant<Tz: TimeZone>(tz: &Tz, at: NaiveDateTime) -> i64 {
    tz.from_local_datetime(&at)
        .earliest()
        .or_else(|| {
            (1..=8).find_map(|q| {
                tz.from_local_datetime(&(at + Duration::minutes(15 * q)))
                    .earliest()
            })
        })
        .map(|t| t.timestamp())
        .unwrap_or_else(|| at.and_utc().timestamp())
}

/// Every change of `events` on the days `from` to `to` (inclusive), as (Unix second, on), in
/// time order (two at the same time: the one listed last counts).
fn occurrences<Tz: TimeZone>(
    tz: &Tz,
    events: &[MosaicPowerEvent],
    from: NaiveDate,
    to: NaiveDate,
) -> Vec<(i64, bool)> {
    let mut out = Vec::new();
    let mut d = from;
    while d <= to {
        for e in events {
            if e.days.is_empty() || e.days.contains(&weekday(d)) {
                let m = u32::from(e.minute.min(DAY - 1));
                if let Some(at) = d.and_hms_opt(m / 60, m % 60, 0) {
                    out.push((instant(tz, at), e.on));
                }
            }
        }
        d += Duration::days(1);
    }
    out.sort_by_key(|o| o.0);
    out
}

/// Whether the schedule has the displays on at `now` (no schedule: on).
pub fn scheduled<Tz: TimeZone>(events: &[MosaicPowerEvent], now: &DateTime<Tz>) -> bool {
    if events.is_empty() {
        return true;
    }
    let today = now.date_naive();
    let t = now.timestamp();
    occurrences(
        &now.timezone(),
        events,
        today - Duration::days(8),
        today + Duration::days(1),
    )
    .into_iter()
    .rev()
    .find(|(at, _)| *at <= t)
    .is_none_or(|(_, on)| on)
}

/// The schedule's next change after `now`: (Unix second, on).
pub fn next_change<Tz: TimeZone>(
    events: &[MosaicPowerEvent],
    now: &DateTime<Tz>,
) -> Option<(i64, bool)> {
    let today = now.date_naive();
    let t = now.timestamp();
    let occ = occurrences(&now.timezone(), events, today, today + Duration::days(8));
    let (at, _) = occ.iter().find(|(at, _)| *at > t)?;
    // Of changes at the same second, the last listed.
    occ.iter().rev().find(|(a, _)| a == at).copied()
}

/// A schedule as people may give it: minutes in a day, days 0 to 6 (sorted, once each), at most
/// [`MAX_EVENTS`] changes.
pub fn check_schedule(events: &[MosaicPowerEvent]) -> Result<Vec<MosaicPowerEvent>, ApiError> {
    if events.len() > MAX_EVENTS {
        return Err(api(
            ErrorCode::BadRequest,
            format!("a schedule has at most {MAX_EVENTS} changes"),
        ));
    }
    events
        .iter()
        .map(|e| {
            if e.minute >= DAY {
                return Err(api(
                    ErrorCode::BadRequest,
                    "minute: 0 to 1439 (minutes after midnight)",
                ));
            }
            if e.days.iter().any(|d| *d > 6) {
                return Err(api(ErrorCode::BadRequest, "days: 0 (Monday) to 6 (Sunday)"));
            }
            let mut days = e.days.clone();
            days.sort_unstable();
            days.dedup();
            Ok(MosaicPowerEvent { days, ..e.clone() })
        })
        .collect()
}

fn rfc3339(t: i64) -> Option<String> {
    chrono::DateTime::from_timestamp(t, 0).map(|t| {
        t.with_timezone(&chrono::Local)
            .to_rfc3339_opts(chrono::SecondsFormat::Secs, false)
    })
}

/// The box can be switched (its `GET box` says [`BoxCapability::Power`]).
pub fn can_power(info: Option<&BoxInfo>) -> bool {
    info.is_some_and(|i| i.capabilities.contains(&BoxCapability::Power))
}

/// `MosaicBox.power` (Vesper Mosaic Display boxes).
pub(super) fn box_power(sb: &StoredBox, info: Option<&BoxInfo>) -> Option<MosaicPower> {
    let p = sb.power.clone().unwrap_or_default();
    let now = chrono::Local::now();
    let t = now.timestamp();
    let manual = p.manual.filter(|m| m.holds(t));
    Some(MosaicPower {
        supported: can_power(info),
        on: p.box_wanted(t, scheduled(&p.schedule, &now)),
        manual: manual.is_some(),
        manual_until: manual.and_then(|m| m.until).and_then(rfc3339),
        next: next_change(&p.schedule, &now).and_then(|(at, on)| {
            Some(MosaicPowerNext {
                at: rfc3339(at)?,
                on,
            })
        }),
        schedule: p.schedule,
    })
}

/// `MosaicScreen.power`: what Vesper wants of screen `n`, with what the box said (`None`: the
/// box doesn't report power).
pub(super) fn screen_power(
    sb: &StoredBox,
    n: u32,
    seen: Option<&client::ScreenState>,
    offline: bool,
) -> Option<MosaicScreenPower> {
    let has = seen?.power.as_ref()?;
    let p = sb.power.clone().unwrap_or_default();
    let now = chrono::Local::now();
    let (on, manual) = p.wanted(n, now.timestamp(), scheduled(&p.schedule, &now));
    Some(MosaicScreenPower {
        on,
        manual,
        state: if offline {
            MosaicPowerState::Unknown
        } else {
            has.state
        },
        cec_present: has.cec_device.is_some(),
        cec: p.cec.contains(&n),
        cec_set: p.cec_of(n).1,
        cec_devices: has.cec_devices.clone(),
        tv: has.tv.clone().filter(|_| !offline),
        problem: has.problem.clone(),
    })
}

impl Mosaic {
    /// Sends a Vesper box's screens what they should be where the box (read just now) has them
    /// otherwise; a refusal becomes the screen's power problem until the next read.
    pub(super) fn sync_power(
        &self,
        machine: &str,
        c: &dyn BoxApi,
        info: Option<&BoxInfo>,
        screens: &mut [client::ScreenState],
    ) {
        if !can_power(info) {
            return;
        }
        let p = {
            let mut s = lock(&self.store);
            let Some(b) = s.boxes.get_mut(machine) else {
                return;
            };
            let Some(p) = b.power.as_mut() else { return };
            let before = p.clone();
            p.tidy(chrono::Local::now().timestamp());
            let p = p.clone();
            if p != before {
                let _ = self.save(&s);
            }
            p
        };
        let now = chrono::Local::now();
        let sched = scheduled(&p.schedule, &now);
        for sc in screens {
            let n = sc.number;
            let Some(has) = sc.power.as_mut() else {
                continue;
            };
            let (on, _) = p.wanted(n, now.timestamp(), sched);
            let (cec, device) = p.cec_of(n);
            // A box before `tv` doesn't know devices: auto is all it can be told.
            let device = device
                .filter(|_| info.is_some_and(|i| i.capabilities.contains(&BoxCapability::Tv)));
            if has.on == on && has.cec == cec && (!cec || has.cec_set == device) {
                continue;
            }
            let body = screen_command(n, on, (cec, device.clone()));
            match c.post("power", &body) {
                Ok(()) => {
                    tracing::info!(box = %machine, screen = n, on, cec, device = ?device, "mosaic: display power");
                    has.on = on;
                    has.cec = cec;
                    has.cec_set = device;
                }
                Err(e) => has.problem = Some(format!("the box didn't take the power change: {e}")),
            }
        }
    }

    /// `POST /mosaic/boxes/{machine}/power` (`n` none) and `…/screens/{n}/power` (blocking):
    /// on or off until the next scheduled change, and a screen's HDMI-CEC use. Kept, then sent.
    pub fn set_power(
        &self,
        site: &Site,
        machine: &str,
        n: Option<u32>,
        p: &PutMosaicPower,
    ) -> Result<(), ApiError> {
        self.managed_box(machine)?;
        let info = lock(&self.live).get(machine).and_then(|l| l.info.clone());
        if !can_power(info.as_ref()) {
            return Err(api(
                ErrorCode::Conflict,
                client::update_needed(info.as_ref(), &["display power"])
                    .unwrap_or_else(|| "the box hasn't been read yet: try again shortly".into()),
            ));
        }
        if let Some(n) = n {
            self.check_screen(machine, n)?;
        }
        if p.cec.is_some() && n.is_none() {
            return Err(api(
                ErrorCode::BadRequest,
                "cec: set for one screen (…/screens/{n}/power)",
            ));
        }
        let cec = p
            .cec
            .as_deref()
            .map(protocol::parse_cec)
            .transpose()
            .map_err(|e| api(ErrorCode::BadRequest, e))?;
        if matches!(cec, Some(Some(Some(_))))
            && !info
                .as_ref()
                .is_some_and(|i| i.capabilities.contains(&BoxCapability::Tv))
        {
            return Err(api(
                ErrorCode::Conflict,
                client::update_needed(info.as_ref(), &["a chosen HDMI-CEC device"])
                    .unwrap_or_else(|| "this box can't take a chosen HDMI-CEC device".into()),
            ));
        }
        if p.on.is_none() && p.cec.is_none() {
            return Err(api(ErrorCode::BadRequest, "on or cec"));
        }
        let now = chrono::Local::now();
        let body = {
            let mut s = lock(&self.store);
            let b = s.boxes.entry(machine.to_string()).or_default();
            let pw = b.power.get_or_insert_with(Default::default);
            pw.tidy(now.timestamp());
            let until = next_change(&pw.schedule, &now).map(|(at, _)| at);
            if let Some(on) = p.on {
                match n {
                    Some(n) => {
                        pw.screens.insert(n, Manual { on, until });
                    }
                    None => {
                        pw.manual = Some(Manual { on, until });
                        pw.screens.clear();
                    }
                }
            }
            if let (Some(c), Some(n)) = (cec, n) {
                pw.set_cec(n, c);
            }
            let sched = scheduled(&pw.schedule, &now);
            let body = match n {
                Some(n) => screen_command(n, pw.wanted(n, now.timestamp(), sched).0, pw.cec_of(n)),
                None => serde_json::json!({"on": pw.box_wanted(now.timestamp(), sched)}),
            };
            self.save(&s)?;
            body
        };
        let r = self.on_box(site, machine, "Kept; the box didn't take it now: ", |c| {
            c.post("power", &body)
        });
        // A box away is switched as kept when it answers again (the poll's power sync).
        let r = self.kept(machine, n.unwrap_or(0), r);
        if r.is_ok() {
            // As the box has it now (the next read says so too).
            let mut live = lock(&self.live);
            if let Some(l) = live.get_mut(machine) {
                for sc in &mut l.screens {
                    if n.is_some_and(|n| n != sc.number) {
                        continue;
                    }
                    if let Some(has) = sc.power.as_mut() {
                        has.on = body["on"].as_bool().unwrap_or(has.on);
                        if let Some(c) = body["cec"].as_bool() {
                            has.cec = c;
                            has.cec_set = body["cecDevice"].as_str().map(str::to_string);
                        }
                        has.problem = None;
                    }
                }
            }
        }
        self.announce(site);
        r
    }

    /// `POST /mosaic/boxes/{machine}/screens/{n}/tv` (blocking): asks the screen's TV over
    /// HDMI-CEC (on, standby, or on and to this box's input; its volume key up or down, 1–20
    /// presses; its mute key, or muted / not muted). Only for a screen an admin set to use
    /// HDMI-CEC, on a box that can (`tv`; `tvVolume` for the volume and mute); the box's
    /// refusal (no CEC there, no TV, the TV not answering, keys while it is in standby or not
    /// yet on) comes back as it said it.
    pub fn ask_tv(
        &self,
        site: &Site,
        machine: &str,
        n: u32,
        p: &PostMosaicTv,
    ) -> Result<(), ApiError> {
        self.managed_box(machine)?;
        self.check_screen(machine, n)?;
        p.check().map_err(|e| api(ErrorCode::BadRequest, e))?;
        let info = lock(&self.live).get(machine).and_then(|l| l.info.clone());
        let can = |c: BoxCapability| info.as_ref().is_some_and(|i| i.capabilities.contains(&c));
        let missing = if !can(BoxCapability::Tv) {
            Some("TV control")
        } else if p.asks_sound() && !can(BoxCapability::TvVolume) {
            Some("TV volume")
        } else {
            None
        };
        if let Some(what) = missing {
            return Err(api(
                ErrorCode::Conflict,
                client::update_needed(info.as_ref(), &[what])
                    .unwrap_or_else(|| "the box hasn't been read yet: try again shortly".into()),
            ));
        }
        let cec = lock(&self.store)
            .boxes
            .get(machine)
            .and_then(|b| b.power.as_ref())
            .is_some_and(|p| p.cec.contains(&n));
        if !cec {
            return Err(api(
                ErrorCode::Conflict,
                "HDMI-CEC is off for this screen: an admin turns it on first",
            ));
        }
        let mut body = serde_json::to_value(p).unwrap_or_default();
        body["screen"] = serde_json::json!(n);
        self.on_box(site, machine, "The TV wasn't asked: ", |c| {
            c.post("tv", &body)
        })?;
        tracing::info!(box = %machine, screen = n, ask = ?p.ask(), volume = ?p.volume, steps = ?p.steps, mute = ?p.mute, "mosaic: TV asked");
        self.kick.notify_one();
        self.announce(site);
        Ok(())
    }

    /// `PUT /mosaic/power-schedule` (blocking): one weekly schedule for each of `machines`
    /// (Vesper Mosaic Display boxes). The manual commands on them end: the schedule decides.
    pub fn set_power_schedule(
        &self,
        site: &Site,
        machines: &[String],
        events: &[MosaicPowerEvent],
    ) -> Result<(), ApiError> {
        self.require_managed()?;
        let events = check_schedule(events)?;
        if machines.is_empty() {
            return Err(api(ErrorCode::BadRequest, "machines: at least one box"));
        }
        for m in machines {
            self.managed_box(m)?;
        }
        {
            let mut s = lock(&self.store);
            for m in machines {
                let pw = s
                    .boxes
                    .entry(m.clone())
                    .or_default()
                    .power
                    .get_or_insert_with(Default::default);
                pw.schedule = events.clone();
                pw.manual = None;
                pw.screens.clear();
            }
            self.save(&s)?;
        }
        self.kick.notify_one();
        self.announce(site);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{FixedOffset, MappedLocalTime};

    fn at(s: &str) -> NaiveDateTime {
        NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M").unwrap()
    }

    fn ev(days: &[u8], hh: u16, mm: u16, on: bool) -> MosaicPowerEvent {
        MosaicPowerEvent {
            days: days.to_vec(),
            minute: hh * 60 + mm,
            on,
        }
    }

    /// A made-up zone: UTC+1, and UTC+2 from 2026-03-29 01:00 UTC to 2026-10-25 01:00 UTC (the
    /// clocks go forward at 02:00 local and back at 03:00 local).
    #[derive(Clone, Copy, Debug)]
    struct Summer;

    impl Summer {
        fn offset_at(utc: &NaiveDateTime) -> FixedOffset {
            let (on, off) = (at("2026-03-29 01:00"), at("2026-10-25 01:00"));
            let h = if *utc >= on && *utc < off { 2 } else { 1 };
            FixedOffset::east_opt(h * 3600).unwrap()
        }
    }

    impl TimeZone for Summer {
        type Offset = FixedOffset;
        fn from_offset(_: &FixedOffset) -> Self {
            Summer
        }
        fn offset_from_local_date(&self, _: &NaiveDate) -> MappedLocalTime<FixedOffset> {
            unimplemented!()
        }
        fn offset_from_local_datetime(
            &self,
            local: &NaiveDateTime,
        ) -> MappedLocalTime<FixedOffset> {
            let fits: Vec<FixedOffset> = [1, 2]
                .into_iter()
                .map(|h| FixedOffset::east_opt(h * 3600).unwrap())
                .filter(|o| {
                    Self::offset_at(&(*local - Duration::seconds(i64::from(o.local_minus_utc()))))
                        == *o
                })
                .collect();
            match fits[..] {
                [] => MappedLocalTime::None,
                [o] => MappedLocalTime::Single(o),
                [a, b] => MappedLocalTime::Ambiguous(b, a),
                _ => unreachable!(),
            }
        }
        fn offset_from_utc_date(&self, _: &NaiveDate) -> FixedOffset {
            unimplemented!()
        }
        fn offset_from_utc_datetime(&self, utc: &NaiveDateTime) -> FixedOffset {
            Self::offset_at(utc)
        }
    }

    fn local(s: &str) -> DateTime<Summer> {
        Summer.from_local_datetime(&at(s)).earliest().unwrap()
    }

    fn utc_of(t: i64) -> NaiveDateTime {
        DateTime::from_timestamp(t, 0).unwrap().naive_utc()
    }

    /// Weekdays on 07:30–22:00, Sunday on 06:00–13:00, else off.
    fn week() -> Vec<MosaicPowerEvent> {
        vec![
            ev(&[0, 1, 2, 3, 4, 5], 7, 30, true),
            ev(&[0, 1, 2, 3, 4, 5], 22, 0, false),
            ev(&[6], 6, 0, true),
            ev(&[6], 13, 0, false),
        ]
    }

    #[test]
    fn no_schedule_is_always_on() {
        assert!(scheduled(&[], &local("2026-11-29 03:00")));
        assert_eq!(next_change(&[], &local("2026-11-29 03:00")), None);
    }

    #[test]
    fn a_weekly_schedule_says_on_or_off() {
        let w = week();
        // 2026-11-23 is a Monday, 2026-11-29 a Sunday.
        assert!(!scheduled(&w, &local("2026-11-23 07:29")));
        assert!(scheduled(&w, &local("2026-11-23 07:30")));
        assert!(scheduled(&w, &local("2026-11-23 21:59")));
        assert!(!scheduled(&w, &local("2026-11-23 22:00")));
        // Saturday night into Sunday morning: off from Saturday's 22:00 until 06:00.
        assert!(!scheduled(&w, &local("2026-11-29 05:59")));
        assert!(scheduled(&w, &local("2026-11-29 12:00")));
        assert!(!scheduled(&w, &local("2026-11-29 18:00")));
        // A change days ago still counts: Sunday's 13:00 off holds until Monday 07:30.
        assert!(!scheduled(&w, &local("2026-11-30 07:00")));

        let next = next_change(&w, &local("2026-11-29 18:00")).unwrap();
        assert!(next.1);
        assert_eq!(next.0, local("2026-11-30 07:30").timestamp());
        // Exactly at a change: the next one.
        let next = next_change(&w, &local("2026-11-30 07:30")).unwrap();
        assert_eq!(
            (next.0, next.1),
            (local("2026-11-30 22:00").timestamp(), false)
        );
    }

    #[test]
    fn every_day_and_ties() {
        // Every day (no days) on at 08:00; an off listed after it at the same minute wins.
        let w = vec![ev(&[], 8, 0, true), ev(&[], 20, 0, false)];
        assert!(scheduled(&w, &local("2026-11-25 12:00")));
        assert!(!scheduled(&w, &local("2026-11-25 07:00")));
        let tie = vec![ev(&[], 8, 0, true), ev(&[2], 8, 0, false)];
        // 2026-11-25 is a Wednesday (2).
        assert!(!scheduled(&tie, &local("2026-11-25 09:00")));
        assert!(scheduled(&tie, &local("2026-11-26 09:00")));
        assert!(!next_change(&tie, &local("2026-11-25 07:00")).unwrap().1);
    }

    #[test]
    fn changes_follow_the_clocks_across_daylight_saving() {
        // Off at 22:00, on at 07:00 every day, in a zone whose clocks change.
        let w = vec![ev(&[], 7, 0, true), ev(&[], 22, 0, false)];
        // Spring: Saturday 23:00 local; the next change is Sunday 07:00 local, which is 05:00
        // UTC (UTC+2 by then), 7 hours of real time.
        let now = local("2026-03-28 23:00");
        let (t, on) = next_change(&w, &now).unwrap();
        assert!(on);
        assert_eq!(utc_of(t), at("2026-03-29 05:00"));
        assert_eq!(t - now.timestamp(), 7 * 3600);
        // Autumn: 9 hours of real time for 8 of the wall clock.
        let now = local("2026-10-24 23:00");
        let (t, _) = next_change(&w, &now).unwrap();
        assert_eq!(utc_of(t), at("2026-10-25 06:00"));
        assert_eq!(t - now.timestamp(), 9 * 3600);
        // On either side of the change, the schedule says the same as the wall clock.
        assert!(!scheduled(&w, &local("2026-03-29 06:59")));
        assert!(scheduled(&w, &local("2026-03-29 07:00")));
        assert!(!scheduled(&w, &local("2026-10-25 06:59")));
        assert!(scheduled(&w, &local("2026-10-25 07:00")));
    }

    #[test]
    fn a_change_in_the_skipped_hour_is_just_after_it_and_a_doubled_one_the_first_time() {
        // 02:30 doesn't exist on 2026-03-29 (02:00 → 03:00): the change happens at 03:00.
        let w = vec![ev(&[], 2, 30, false), ev(&[], 12, 0, true)];
        let (t, on) = next_change(&w, &local("2026-03-29 01:00")).unwrap();
        assert!(!on);
        assert_eq!(utc_of(t), at("2026-03-29 01:00"), "03:00 local at UTC+2");
        assert!(scheduled(&w, &local("2026-03-29 01:59")));
        assert!(!scheduled(&w, &local("2026-03-29 03:05")));
        // 02:30 happens twice on 2026-10-25 (03:00 → 02:00): the first, at UTC+2.
        let (t, _) = next_change(&w, &local("2026-10-25 01:00")).unwrap();
        assert_eq!(utc_of(t), at("2026-10-25 00:30"));
    }

    #[test]
    fn a_manual_command_holds_until_the_next_change() {
        let w = week();
        let mut p = StoredPower {
            schedule: w.clone(),
            ..Default::default()
        };
        // Monday 23:00 (off by the schedule): an admin switches the box on.
        let now = local("2026-11-23 23:00");
        let until = next_change(&w, &now).map(|c| c.0);
        p.manual = Some(Manual { on: true, until });
        let sched = |t: &str| scheduled(&w, &local(t));
        let ts = |t: &str| local(t).timestamp();
        assert_eq!(
            p.wanted(1, ts("2026-11-23 23:00"), sched("2026-11-23 23:00")),
            (true, false)
        );
        assert!(p.box_wanted(ts("2026-11-24 07:29"), sched("2026-11-24 07:29")));
        // At Tuesday 07:30 the schedule takes over (on), and at 22:00 it is off again.
        assert!(p.box_wanted(ts("2026-11-24 07:30"), sched("2026-11-24 07:30")));
        assert!(!p.box_wanted(ts("2026-11-24 22:00"), sched("2026-11-24 22:00")));
        p.tidy(ts("2026-11-24 07:30"));
        assert_eq!(p.manual, None, "it ran out");

        // One screen off by hand on Tuesday noon: the others follow the schedule; it comes
        // back at the next change (22:00 off, then on at 07:30 Wednesday).
        let until = next_change(&w, &local("2026-11-24 12:00")).map(|c| c.0);
        p.screens.insert(2, Manual { on: false, until });
        let t = ts("2026-11-24 12:00");
        assert_eq!(p.wanted(2, t, true), (false, true));
        assert_eq!(p.wanted(1, t, true), (true, false));
        assert_eq!(p.wanted(2, ts("2026-11-25 08:00"), true), (true, false));

        // Without a schedule a manual command holds until changed.
        let p = StoredPower {
            manual: Some(Manual {
                on: false,
                until: next_change(&[], &now).map(|c| c.0),
            }),
            ..Default::default()
        };
        assert_eq!(p.manual.unwrap().until, None);
        assert!(!p.box_wanted(ts("2027-01-01 12:00"), true));
    }

    #[test]
    fn schedules_are_checked() {
        let ok = check_schedule(&[ev(&[4, 0, 4], 8, 0, true)]).unwrap();
        assert_eq!(ok[0].days, [0, 4]);
        assert!(check_schedule(&[ev(&[7], 8, 0, true)]).is_err());
        assert!(check_schedule(&[ev(&[], 24, 0, true)]).is_err());
        let many: Vec<MosaicPowerEvent> = (0..65).map(|i| ev(&[], 0, i, true)).collect();
        assert!(check_schedule(&many).is_err());
    }

    #[test]
    fn stored_power_keeps_only_what_it_has() {
        let mut b = StoredBox::default();
        assert_eq!(serde_json::to_value(&b).unwrap().get("power"), None);
        b.power = Some(StoredPower {
            schedule: vec![ev(&[6], 9, 0, true)],
            cec: [2].into(),
            ..Default::default()
        });
        let j = serde_json::to_value(&b).unwrap();
        assert_eq!(
            j["power"],
            serde_json::json!({"schedule": [{"days": [6], "minute": 540, "on": true}], "cec": [2]})
        );
        let back: StoredBox = serde_json::from_value(j).unwrap();
        assert_eq!(back.power, b.power);
    }

    #[test]
    fn a_screens_cec_setting_maps_to_the_boxs_power_command() {
        // `cec: [2]` kept before devices could be chosen reads as auto: nothing to convert.
        let mut p: StoredPower = serde_json::from_value(serde_json::json!({"cec": [2]})).unwrap();
        assert_eq!(p.cec_of(2), (true, None));
        assert_eq!(p.cec_of(1), (false, None));
        assert_eq!(
            screen_command(2, true, p.cec_of(2)),
            serde_json::json!({"screen": 2, "on": true, "cec": true})
        );
        // A device: sent with it, and kept beside the set.
        p.set_cec(2, protocol::parse_cec("/dev/cec1").unwrap());
        assert_eq!(p.cec_of(2), (true, Some("/dev/cec1".into())));
        assert_eq!(
            screen_command(2, false, p.cec_of(2)),
            serde_json::json!({"screen": 2, "on": false, "cec": true, "cecDevice": "/dev/cec1"})
        );
        assert_eq!(
            serde_json::to_value(&p).unwrap(),
            serde_json::json!({"cec": [2], "cecDevice": {"2": "/dev/cec1"}})
        );
        // Back to auto drops the device; off drops both.
        p.set_cec(2, protocol::parse_cec("auto").unwrap());
        assert_eq!(p.cec_of(2), (true, None));
        p.set_cec(2, Some(Some("/dev/cec0".into())));
        p.set_cec(2, protocol::parse_cec("off").unwrap());
        assert_eq!(p.cec_of(2), (false, None));
        assert!(p.cec_device.is_empty());
        assert_eq!(
            screen_command(2, true, p.cec_of(2)),
            serde_json::json!({"screen": 2, "on": true, "cec": false})
        );
    }
}
