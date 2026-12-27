//! Which playlists' media come first to a server, and which it keeps: the one rule
//! ([`playlists`]) behind a show box's media cache ([`super::mirror`]) and the order a restore
//! brings files back in ([`restore_order`]).
//!
//! 1. Playlists dated from today to [`DAYS_AHEAD`] days ahead, the soonest first (one with a
//!    time after one for the whole day), then yesterday's (a service past midnight, a clock that
//!    is off).
//! 2. Playlists marked to be kept on this server ([`model::KeepDownloaded`]).
//! 3. Playlists used on this server in the last [`DAYS_USED`] days, the latest first (the
//!    server's `playlist_use` says what counts): for churches that never set a date.
//! 4. The rest, unless the server keeps only the first three ([`model::CodexKeep::Upcoming`]).
//!
//! A date is a calendar date without a time zone; the clock that counts is the one of the server
//! that copies the media.

use crate::Shared;
use crate::data::CollectionContent;
use chrono::{NaiveDate, NaiveTime};
use model::{CodexKeep, PlaylistId, PlaylistNode, PlaylistNodeKind, ServiceDate};
use protocol::ApiError;
use std::collections::{BTreeSet, HashMap};

/// A playlist is upcoming up to this many days before its date...
pub const DAYS_AHEAD: i64 = 14;
/// ...and until this many days after it.
pub const DAYS_BACK: i64 = 1;
/// A playlist is recently used until this many days after it was.
pub const DAYS_USED: i64 = 14;
/// At most this many servers chosen for a playlist.
pub const MAX_SERVERS: usize = 200;

/// The playlists whose media a server keeps, in the order they are to come.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Kept {
    /// The upcoming ones, then the marked, then the recently used: before everything else.
    pub first: Vec<PlaylistId>,
    /// The others it keeps.
    pub rest: Vec<PlaylistId>,
}

/// The rule (see the module docs), for the server `server_id` on the day `today` with the
/// setting `keep`. `used`: days playlists were used there, in any order.
pub fn playlists<'a>(
    nodes: impl IntoIterator<Item = &'a PlaylistNode>,
    server_id: &str,
    used: &[(PlaylistId, NaiveDate)],
    today: NaiveDate,
    keep: CodexKeep,
) -> Kept {
    // How many days ago each was last used (a day of a clock that was wrong doesn't count).
    let mut ago: HashMap<PlaylistId, i64> = HashMap::new();
    for (id, day) in used {
        let days = (today - *day).num_days();
        if (0..=DAYS_USED).contains(&days) {
            let d = ago.entry(*id).or_insert(days);
            *d = days.min(*d);
        }
    }
    let (mut dated, mut marked) = (Vec::new(), Vec::new());
    let (mut recent, mut rest) = (Vec::new(), Vec::new());
    for n in nodes {
        if !matches!(n.kind, PlaylistNodeKind::Playlist { .. }) {
            continue;
        }
        let place = (n.sort_key.as_str(), n.id.0);
        let upcoming = n
            .service_date
            .as_ref()
            .and_then(parse)
            .filter(|(d, _)| (-DAYS_BACK..=DAYS_AHEAD).contains(&(*d - today).num_days()));
        if let Some((date, time)) = upcoming {
            dated.push((date < today, date, time, place, n.id));
        } else if n.keep.on_server(server_id) {
            marked.push((place, n.id));
        } else if let Some(days) = ago.get(&n.id) {
            recent.push((*days, place, n.id));
        } else {
            rest.push((place, n.id));
        }
    }
    dated.sort();
    marked.sort();
    recent.sort();
    rest.sort();
    if keep == CodexKeep::Upcoming {
        rest.clear();
    }
    Kept {
        first: dated
            .into_iter()
            .map(|d| d.4)
            .chain(marked.into_iter().map(|m| m.1))
            .chain(recent.into_iter().map(|r| r.2))
            .collect(),
        rest: rest.into_iter().map(|r| r.1).collect(),
    }
}

/// The rule for this server now, over the documents `c`.
pub fn now(sh: &Shared, c: &CollectionContent, keep: CodexKeep) -> Kept {
    playlists(
        c.playlists.values(),
        &sh.auth().identity().id.to_string(),
        &sh.playlist_uses(),
        chrono::Local::now().date_naive(),
        keep,
    )
}

/// While a restore brings the library's files back: the media of the upcoming, marked and
/// recently used playlists come right after what people asked for. Nothing else is touched.
pub fn restore_order(sh: &Shared) {
    if !sh.library().restoring() {
        return;
    }
    let data = sh.data();
    let kept = now(sh, &data.content, CodexKeep::Upcoming);
    let items = super::mirror::playlist_items(&data.content, &kept.first);
    sh.library().bring_next(&items);
}

/// The date and time of `d`, when they can be read.
fn parse(d: &ServiceDate) -> Option<(NaiveDate, Option<NaiveTime>)> {
    let date = NaiveDate::parse_from_str(&d.date, "%Y-%m-%d").ok()?;
    let time = match &d.time {
        Some(t) => Some(NaiveTime::parse_from_str(t, "%H:%M").ok()?),
        None => None,
    };
    Some((date, time))
}

/// `d` as it is stored (`YYYY-MM-DD`, `HH:MM`), or why not.
pub fn clean_date(d: &ServiceDate) -> Result<ServiceDate, ApiError> {
    let (date, time) = parse(d).ok_or_else(|| {
        ApiError::invalid(
            "serviceDate",
            "the date is YYYY-MM-DD and the time HH:MM (24 hours)",
        )
    })?;
    Ok(ServiceDate {
        date: date.format("%Y-%m-%d").to_string(),
        time: time.map(|t| t.format("%H:%M").to_string()),
    })
}

/// `k` as it is stored (each server once), or why not.
pub fn clean_keep(k: model::KeepDownloaded) -> Result<model::KeepDownloaded, ApiError> {
    let servers = match k {
        model::KeepDownloaded::Servers { servers } => servers,
        model::KeepDownloaded::Unknown => {
            return Err(ApiError::invalid("keep", "off, everywhere or servers"));
        }
        other => return Ok(other),
    };
    let mut seen = BTreeSet::new();
    let servers: Vec<model::KeepServer> = servers
        .into_iter()
        .map(|s| model::KeepServer {
            id: s.id.trim().to_string(),
            name: s.name.trim().chars().take(200).collect(),
        })
        .filter(|s| !s.id.is_empty() && seen.insert(s.id.clone()))
        .collect();
    if servers.is_empty() || servers.len() > MAX_SERVERS {
        return Err(ApiError::invalid(
            "keep",
            format!("choose 1 to {MAX_SERVERS} servers"),
        ));
    }
    Ok(model::KeepDownloaded::Servers { servers })
}

#[cfg(test)]
mod tests {
    use super::*;
    use model::{KeepDownloaded, KeepServer};

    fn day(s: &str) -> NaiveDate {
        s.parse().unwrap()
    }

    fn list(name: &str, date: Option<(&str, Option<&str>)>, keep: KeepDownloaded) -> PlaylistNode {
        PlaylistNode {
            name: name.into(),
            sort_key: name.into(),
            service_date: date.map(|(d, t)| ServiceDate {
                date: d.into(),
                time: t.map(Into::into),
            }),
            keep,
            ..PlaylistNode::default()
        }
    }

    fn on(ids: &[&str]) -> KeepDownloaded {
        KeepDownloaded::Servers {
            servers: ids
                .iter()
                .map(|i| KeepServer {
                    id: i.to_string(),
                    name: String::new(),
                })
                .collect(),
        }
    }

    fn names(nodes: &[PlaylistNode], ids: &[PlaylistId]) -> Vec<String> {
        ids.iter()
            .map(|i| nodes.iter().find(|n| n.id == *i).unwrap().name.clone())
            .collect()
    }

    #[test]
    fn soonest_date_first_then_marked_then_recently_used_then_the_rest() {
        let off = || KeepDownloaded::Off;
        let nodes = [
            list("a plain", None, off()),
            list("b marked everywhere", None, KeepDownloaded::Everywhere),
            list("c next week", Some(("2027-01-03", None)), off()),
            list(
                "d today, evening",
                Some(("2026-12-27", Some("18:00"))),
                off(),
            ),
            list(
                "e today, morning",
                Some(("2026-12-27", Some("09:30"))),
                off(),
            ),
            list("f today", Some(("2026-12-27", None)), off()),
            list("g yesterday", Some(("2026-12-26", None)), off()),
            list("h marked here", None, on(&["me", "other"])),
            list("i marked elsewhere", None, on(&["other"])),
            list(
                "j long ago, marked",
                Some(("2026-04-05", None)),
                KeepDownloaded::Everywhere,
            ),
            list("k long ago", Some(("2026-04-05", None)), off()),
            list("l unreadable", Some(("next Sunday", None)), off()),
            PlaylistNode {
                kind: PlaylistNodeKind::Folder,
                ..list(
                    "m folder",
                    Some(("2026-12-27", None)),
                    KeepDownloaded::Everywhere,
                )
            },
            list("n used 14 days ago", None, off()),
            list("o used last week", None, off()),
            list("p used 15 days ago", None, off()),
            list("q used by a wrong clock", None, off()),
        ];
        let id = |name: &str| nodes.iter().find(|n| n.name == name).unwrap().id;
        let used = [
            (id("n used 14 days ago"), day("2026-12-13")),
            (id("o used last week"), day("2026-11-01")),
            (id("o used last week"), day("2026-12-20")),
            (id("p used 15 days ago"), day("2026-12-12")),
            (id("q used by a wrong clock"), day("2030-01-01")),
            (id("b marked everywhere"), day("2026-12-27")),
        ];
        let rule = |keep| playlists(&nodes, "me", &used, day("2026-12-27"), keep);
        let all = rule(CodexKeep::All);
        let first = [
            "f today",
            "e today, morning",
            "d today, evening",
            "c next week",
            "g yesterday",
            "b marked everywhere",
            "h marked here",
            "j long ago, marked",
            "o used last week",
            "n used 14 days ago",
        ];
        assert_eq!(names(&nodes, &all.first), first);
        assert_eq!(
            names(&nodes, &all.rest),
            [
                "a plain",
                "i marked elsewhere",
                "k long ago",
                "l unreadable",
                "p used 15 days ago",
                "q used by a wrong clock"
            ]
        );
        // A small disk: only the first ones.
        let few = rule(CodexKeep::Upcoming);
        assert_eq!(names(&nodes, &few.first), first);
        assert!(few.rest.is_empty());
        // A setting of a newer version keeps everything.
        assert_eq!(rule(CodexKeep::Unknown), all);
    }

    #[test]
    fn upcoming_is_yesterday_to_14_days_ahead() {
        let nodes = [list(
            "Sunday",
            Some(("2027-01-03", None)),
            KeepDownloaded::Off,
        )];
        let kept = |today: &str| {
            !playlists(&nodes, "me", &[], day(today), CodexKeep::Upcoming)
                .first
                .is_empty()
        };
        assert!(!kept("2026-12-19"));
        assert!(kept("2026-12-20"), "14 days ahead");
        assert!(kept("2027-01-03"));
        assert!(kept("2027-01-04"), "the day after");
        assert!(!kept("2027-01-05"));
    }

    #[test]
    fn dates_and_marks_are_checked() {
        let d = |date: &str, time: Option<&str>| {
            clean_date(&ServiceDate {
                date: date.into(),
                time: time.map(Into::into),
            })
        };
        assert_eq!(d("2026-12-27", None).unwrap().time, None);
        let t = d("2026-12-27", Some("9:30")).unwrap();
        assert_eq!(t.time.as_deref(), Some("09:30"));
        for bad in [
            d("2026-02-30", None),
            d("27.12.2026", None),
            d("2026-12-27", Some("25:00")),
        ] {
            assert_eq!(bad.unwrap_err().field.as_deref(), Some("serviceDate"));
        }
        assert_eq!(
            clean_keep(on(&["a", " a ", "", "b"])).unwrap(),
            on(&["a", "b"])
        );
        assert!(clean_keep(on(&[""])).is_err());
        assert_eq!(
            clean_keep(KeepDownloaded::Everywhere).unwrap(),
            KeepDownloaded::Everywhere
        );
    }
}
