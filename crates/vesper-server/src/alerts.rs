//! Drops acknowledged alerts that are over ([`protocol::alerts`]), so that the same problem
//! shows again the next time.
//!
//! Every [`EVERY`], and only while something is acknowledged, this looks at what it can see: the
//! faults of this server and the site's others, the devices list, the Launchers' reports, the
//! cloud copies and the restores. An alert is over once what it was about could be looked at and
//! it wasn't there for [`OVER_FOR`]: a program that keeps crashing runs for moments in between,
//! and right after a start the lists are still filling. What can't be looked at (a device that is
//! offline, a PC that is switched off) says nothing: those alerts stay.

use crate::faults::{self, Others};
use crate::{Shared, lock};
use protocol::{
    DeviceHealth, LauncherEntry, ProductState, RestoreState, SiteDevice, THIS_SERVER, UpdateResult,
    cloud_key, fault_key, install_key, offline_key, problem_key, restore_key, stopped_key,
    update_key,
};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use vesper_codex::site_codexes;

/// How often it looks.
const EVERY: Duration = Duration::from_secs(5);
/// Gone for this long is over.
const OVER_FOR: Duration = Duration::from_secs(60);

/// Since when each acknowledged alert isn't there any more, by key.
#[derive(Default)]
pub struct Watch(Mutex<HashMap<String, Instant>>);

/// What could be seen.
#[derive(Default)]
struct Seen {
    /// The alerts there are now.
    on: HashSet<String>,
    /// What was looked at: a kind of alert (`cloud`), or a kind on one machine
    /// (`problem:<fingerprint>`).
    looked: HashSet<String>,
}

/// A key's kind and the machine it is about.
fn parts(key: &str) -> (&str, &str) {
    let (kind, rest) = key.split_once(':').unwrap_or((key, ""));
    (kind, rest.split(':').next().unwrap_or_default())
}

impl Seen {
    fn look(&mut self, kind: &str, machine: &str) {
        self.looked.insert(format!("{kind}:{machine}"));
    }

    fn looked_for(&self, key: &str) -> bool {
        let (kind, machine) = parts(key);
        self.looked.contains(kind) || self.looked.contains(&format!("{kind}:{machine}"))
    }

    /// Notes device `fp` as the devices list has it (`None`: not in the site).
    fn device(&mut self, fp: &str, d: Option<&SiteDevice>) {
        let Some(d) = d.filter(|d| d.health != DeviceHealth::Removed) else {
            for kind in ["fault", "problem", "offline"] {
                self.look(kind, fp);
            }
            return;
        };
        match d.health {
            DeviceHealth::Offline => {
                self.look("offline", fp);
                let last = d.last_seen.as_deref().unwrap_or_default();
                self.on.insert(offline_key(fp, last));
            }
            DeviceHealth::Online | DeviceHealth::NeedsAttention => {
                self.look("offline", fp);
                self.look("problem", fp);
                self.on
                    .extend(d.problems.iter().map(|p| problem_key(fp, p)));
            }
            // (Not itself for the moment.)
            DeviceHealth::Restarting | DeviceHealth::Updating | DeviceHealth::Removed => {}
        }
    }

    /// Notes what a machine's Launcher reports. One that is silent said it long ago.
    fn launcher(&mut self, l: &LauncherEntry) {
        if !l.online {
            return;
        }
        let id = l.report.machine_id.as_str();
        for kind in ["stopped", "update", "install"] {
            self.look(kind, id);
        }
        for p in &l.report.products {
            // (On its way: it may fail again in a moment.)
            if matches!(
                p.state,
                ProductState::Failed
                    | ProductState::Starting
                    | ProductState::Updating
                    | ProductState::RollingBack
                    | ProductState::Unknown
            ) {
                self.on.insert(stopped_key(id, &p.product));
            }
            if let Some(u) = &p.last_update
                && u.result == UpdateResult::Failed
            {
                self.on.insert(update_key(id, &p.product, &u.at));
            }
        }
        for f in &l.report.failed_installs {
            self.on.insert(install_key(id, &f.product, &f.outcome.at));
        }
    }
}

/// The acknowledged alerts that are over by now.
fn over(
    acknowledged: &HashSet<String>,
    seen: &Seen,
    absent: &mut HashMap<String, Instant>,
    now: Instant,
) -> Vec<String> {
    absent.retain(|k, _| acknowledged.contains(k));
    let mut out = Vec::new();
    for key in acknowledged {
        if seen.on.contains(key) || !seen.looked_for(key) {
            absent.remove(key);
            continue;
        }
        let since = *absent.entry(key.clone()).or_insert(now);
        if now.saturating_duration_since(since) >= OVER_FOR {
            out.push(key.clone());
        }
    }
    out
}

/// Looks at everything `acknowledged` is about. Blocking, but never for another machine.
fn look(sh: &Arc<Shared>, acknowledged: &HashSet<String>, seen: &mut Seen) {
    let any = |kinds: &[&str]| acknowledged.iter().any(|k| kinds.contains(&parts(k).0));
    let own = sh.site.idn_node_status().fingerprint;
    if any(&["fault"]) {
        let me = own.as_deref().unwrap_or(THIS_SERVER);
        let now = faults::now(sh);
        seen.on.extend(now.faults.iter().map(|f| fault_key(me, f)));
        seen.look("fault", me);
        // (Acknowledged while this machine had no fingerprint yet: it has another key now.)
        seen.look("fault", THIS_SERVER);
    }
    // (Empty: the site isn't up, which says nothing about its devices.)
    let devices = sh.site.devices();
    if !devices.is_empty() {
        let codex = sh.codex_server();
        let about: HashSet<&str> = (acknowledged.iter().map(|k| parts(k)))
            .filter(|(kind, _)| matches!(*kind, "fault" | "problem" | "offline"))
            .map(|(_, fp)| fp)
            .filter(|fp| *fp != THIS_SERVER)
            .collect();
        for fp in about {
            let d = devices.iter().find(|d| d.fingerprint == fp);
            let me = own.as_deref() == Some(fp);
            // (This server may have no device in the site: its faults are its own to say.)
            if d.is_some() || !me {
                seen.device(fp, d);
            }
            let there = d.is_some_and(|d| {
                matches!(
                    d.health,
                    DeviceHealth::Online | DeviceHealth::NeedsAttention
                )
            });
            if there
                && !me
                && acknowledged.iter().any(|k| parts(k) == ("fault", fp))
                && site_codexes::is_vesper(&codex, fp)
                && let Some(said) = Others::heard(sh, fp)
            {
                seen.look("fault", fp);
                (seen.on).extend(said.faults.iter().map(|f| fault_key(fp, f)));
            }
        }
    }
    if any(&["stopped", "update", "install"]) {
        for l in sh.updates.launchers() {
            seen.launcher(&l);
        }
    }
    if any(&["cloud"])
        && let Some(b) = sh.site.backups_stand()
    {
        seen.looked.insert("cloud".into());
        for m in &b.machines {
            for j in &m.jobs {
                for (on, late) in [(j.failing, false), (j.overdue, true)] {
                    if on {
                        seen.on.insert(cloud_key(&m.fingerprint, &j.name, late));
                    }
                }
            }
        }
    }
}

async fn sweep(sh: &Arc<Shared>) {
    let acknowledged = sh.site.acknowledged_keys();
    if acknowledged.is_empty() {
        lock(&sh.alerts.0).clear();
        return;
    }
    let mut seen = Seen::default();
    if acknowledged.iter().any(|k| parts(k).0 == "restore")
        && let Ok(all) = sh.backups.restores(&sh.codex_server()).await
    {
        seen.looked.insert("restore".into());
        let failed = all.iter().filter(|r| r.state == RestoreState::Failed);
        seen.on.extend(failed.map(|r| restore_key(&r.id)));
    }
    let sh = sh.clone();
    let swept = tokio::task::spawn_blocking(move || {
        look(&sh, &acknowledged, &mut seen);
        let gone = over(
            &acknowledged,
            &seen,
            &mut lock(&sh.alerts.0),
            Instant::now(),
        );
        if !gone.is_empty() {
            sh.site.alerts_over(&gone);
        }
    });
    if let Err(e) = swept.await {
        tracing::warn!("looking at the acknowledged alerts: {e}");
    }
}

/// Looks until the server stops.
pub async fn run(sh: Arc<Shared>, mut stop: tokio::sync::watch::Receiver<bool>) {
    loop {
        tokio::select! {
            _ = tokio::time::sleep(EVERY) => {}
            _ = stop.wait_for(|s| *s) => return,
        }
        sweep(&sh).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn set(keys: &[&str]) -> HashSet<String> {
        keys.iter().map(|k| k.to_string()).collect()
    }

    #[test]
    fn over_once_it_is_gone_for_a_while_and_only_where_one_can_look() {
        let key = "stopped:m-1:cantor";
        let acked = set(&[key]);
        let mut absent = HashMap::new();
        let t = Instant::now();
        let at = |s| t + Duration::from_secs(s);
        let mut seen = Seen::default();
        // Nobody can say how it is: it stays, however long.
        assert!(over(&acked, &seen, &mut absent, at(0)).is_empty());
        assert!(over(&acked, &seen, &mut absent, at(900)).is_empty());
        // Gone for a moment, and there again.
        seen.look("stopped", "m-1");
        assert!(over(&acked, &seen, &mut absent, at(1000)).is_empty());
        assert!(over(&acked, &seen, &mut absent, at(1050)).is_empty());
        seen.on.insert(key.into());
        assert!(over(&acked, &seen, &mut absent, at(1055)).is_empty());
        // Gone for good: counted anew.
        seen.on.clear();
        assert!(over(&acked, &seen, &mut absent, at(1060)).is_empty());
        assert!(over(&acked, &seen, &mut absent, at(1119)).is_empty());
        assert_eq!(over(&acked, &seen, &mut absent, at(1120)), [key]);
        // Another machine's, and one taken back meanwhile.
        let other = set(&["stopped:m-2:cantor"]);
        assert!(over(&other, &seen, &mut absent, at(1200)).is_empty());
        assert!(absent.is_empty());
    }

    fn device(health: &str) -> SiteDevice {
        let mut d = SiteDevice {
            health: serde_json::from_value(json!(health)).unwrap(),
            ..blank()
        };
        d.last_seen = Some("2026-12-30T09:00:00Z".into());
        d.problems = vec![protocol::DeviceProblem {
            key: "clock_unlocked:warning".into(),
            problem: "clock_unlocked".into(),
            level: protocol::SiteEventLevel::Warning,
            text: "clock not locked".into(),
            fields: json!({}),
        }];
        d
    }

    /// A device with nothing but what every list has.
    fn blank() -> SiteDevice {
        serde_json::from_value(json!({
            "fingerprint": "ab", "name": "Lobby", "kind": "output", "health": "online",
            "problems": [], "restarting": [], "node": true
        }))
        .expect("a device")
    }

    #[test]
    fn a_device_that_is_away_says_nothing_about_its_problems() {
        let problem = "problem:ab:clock_unlocked:warning";
        let offline = "offline:ab:2026-12-30T09:00:00Z";
        let see = |d: Option<&SiteDevice>| {
            let mut s = Seen::default();
            s.device("ab", d);
            // (For each key: is it there; could one look?)
            [problem, offline].map(|k| (s.on.contains(k), s.looked_for(k)))
        };
        let (there, gone, unknown) = ((true, true), (false, true), (false, false));
        assert_eq!(see(Some(&device("needsAttention"))), [there, gone]);
        assert_eq!(see(Some(&device("offline"))), [unknown, there]);
        assert_eq!(see(Some(&device("restarting"))), [unknown, unknown]);
        // Left the site: whatever it was, it is over.
        assert_eq!(see(Some(&device("removed"))), [gone, gone]);
        assert_eq!(see(None), [gone, gone]);
    }
}
