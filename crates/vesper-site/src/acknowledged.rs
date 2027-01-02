//! The alerts somebody acknowledged (`/api/v1/site/alerts/acknowledged`): they leave the counts
//! and the orange and red dots of Vesper Site Manager and wait in its "Acknowledged" list.
//!
//! An alert is known by its key ([`protocol::alerts`]), which says which occurrence of a problem
//! it is: the same problem later, or a worse one, has another key and shows again. What is over
//! is dropped from here by the server, which sees the faults, the devices and the Launchers'
//! reports ([`Site::alerts_over`]).
//!
//! Kept in `<data>/machine/acknowledged.json`, the oldest first, at most [`MOST`].

use super::*;
use protocol::{ALERT_KINDS, AcknowledgeAlert, AcknowledgedAlert, SiteEventName};
use std::collections::HashSet;

/// At most this many are kept; past it the oldest goes.
const MOST: usize = 500;
/// The longest key taken, in bytes.
const KEY_MAX: usize = 1024;
/// Text past this many characters is cut off.
const TEXT_MAX: usize = 500;
/// The same for a machine's name.
const MACHINE_MAX: usize = 200;

/// The list and its file.
pub(super) struct Acknowledged {
    file: PathBuf,
    /// The oldest first.
    list: Vec<AcknowledgedAlert>,
}

impl Acknowledged {
    pub(super) fn load(machine: &Path) -> Self {
        let file = machine.join("acknowledged.json");
        let list = match std::fs::read(&file) {
            Ok(b) => serde_json::from_slice(&b).unwrap_or_else(|e| {
                // Only alerts that show again: the server starts without them.
                tracing::error!("{} is damaged: {e}", file.display());
                if let Err(e) = vesper_core::fs::keep_aside(&file) {
                    tracing::warn!("keeping the damaged {} aside: {e}", file.display());
                }
                Vec::new()
            }),
            Err(e) => {
                if e.kind() != std::io::ErrorKind::NotFound {
                    tracing::error!("reading {}: {e}", file.display());
                }
                Vec::new()
            }
        };
        Acknowledged { file, list }
    }

    /// Takes `list` once it is on the disk, so what is answered is what a restart finds.
    fn put(&mut self, mut list: Vec<AcknowledgedAlert>) -> std::io::Result<()> {
        let over = list.len().saturating_sub(MOST);
        list.drain(..over);
        let bytes = serde_json::to_vec_pretty(&list).map_err(std::io::Error::other)?;
        write_atomic(&self.file, &bytes)?;
        self.list = list;
        Ok(())
    }

    /// Adds an alert. `false`: it was acknowledged already, and stays as it was.
    fn add(&mut self, a: AcknowledgedAlert) -> std::io::Result<bool> {
        if self.list.iter().any(|x| x.key == a.key) {
            return Ok(false);
        }
        let mut list = self.list.clone();
        list.push(a);
        self.put(list)?;
        Ok(true)
    }

    /// Takes out those `gone` says. What was taken out.
    fn take(
        &mut self,
        gone: impl Fn(&AcknowledgedAlert) -> bool,
    ) -> std::io::Result<Vec<AcknowledgedAlert>> {
        let (out, left): (Vec<_>, Vec<_>) = self.list.iter().cloned().partition(gone);
        if !out.is_empty() {
            self.put(left)?;
        }
        Ok(out)
    }
}

/// Words as they are kept and logged: one line, not endless.
fn one_line(s: &str, most: usize) -> String {
    let line = s.split_whitespace().collect::<Vec<_>>().join(" ");
    line.chars()
        .filter(|c| !c.is_control())
        .take(most)
        .collect()
}

/// Who acts, by the name people know: the user who signed in, else the PC.
fn who(actor: &Actor) -> String {
    if actor.signed_in
        && let Some(u) = &actor.user
    {
        return u.clone();
    }
    if let Some(pc) = &actor.pc {
        return pc.name.clone();
    }
    if actor.local || actor.client.is_empty() {
        return "The server's own PC".into();
    }
    actor.client.clone()
}

fn not_saved(e: std::io::Error) -> ApiError {
    api_err(ErrorCode::Internal, format!("it couldn't be saved: {e}"))
}

impl Site {
    /// `GET /api/v1/site/alerts/acknowledged`: the newest first.
    pub fn acknowledged(&self) -> Vec<AcknowledgedAlert> {
        let a = lock(&self.acknowledged);
        a.list.iter().rev().cloned().collect()
    }

    /// The keys of the acknowledged alerts.
    pub fn acknowledged_keys(&self) -> HashSet<String> {
        let a = lock(&self.acknowledged);
        a.list.iter().map(|x| x.key.clone()).collect()
    }

    /// `POST /api/v1/site/alerts/acknowledged` (admins). Acknowledged already: as it was.
    pub fn acknowledge(
        &self,
        actor: &Actor,
        want: AcknowledgeAlert,
    ) -> Result<Vec<AcknowledgedAlert>, ApiError> {
        let machine = want.machine.as_deref().map(|m| one_line(m, MACHINE_MAX));
        let alert = AcknowledgedAlert {
            key: want.key,
            text: one_line(&want.text, TEXT_MAX),
            machine: machine.filter(|m| !m.is_empty()),
            by: who(actor),
            at: rfc3339(unix_now()),
        };
        let r = (|| {
            self.require(actor, Role::Admin)?;
            let kind = alert.key.split_once(':').map(|(kind, _)| kind);
            if !kind.is_some_and(|k| ALERT_KINDS.contains(&k)) || alert.key.len() > KEY_MAX {
                return Err(api_err(
                    ErrorCode::BadRequest,
                    "`key` isn't the key of an alert that can be acknowledged",
                ));
            }
            if alert.text.is_empty() {
                return Err(api_err(
                    ErrorCode::BadRequest,
                    "`text` says what is acknowledged",
                ));
            }
            lock(&self.acknowledged)
                .add(alert.clone())
                .map_err(not_saved)
        })();
        self.alert_done(actor, "alert/acknowledge", &alert, r.as_ref().err());
        if r? {
            self.alert_said(
                SiteEventName::AlertAcknowledged,
                format!("{} acknowledged: {}", alert.by, alert.text),
                &alert,
            );
        }
        Ok(self.acknowledged())
    }

    /// `POST /api/v1/site/alerts/acknowledged/undo` (admins): the alert shows again. One that
    /// isn't in the list (any more) is no mistake: it is over, or somebody was faster.
    pub fn undo_acknowledge(
        &self,
        actor: &Actor,
        key: &str,
    ) -> Result<Vec<AcknowledgedAlert>, ApiError> {
        let r = self.require(actor, Role::Admin).and_then(|_| {
            lock(&self.acknowledged)
                .take(|a| a.key == key)
                .map_err(not_saved)
        });
        let none = AcknowledgedAlert {
            key: one_line(key, KEY_MAX),
            text: String::new(),
            machine: None,
            by: String::new(),
            at: String::new(),
        };
        let was = r.as_ref().ok().and_then(|out| out.first());
        self.alert_done(actor, "alert/undo", was.unwrap_or(&none), r.as_ref().err());
        for a in r? {
            self.alert_said(
                SiteEventName::AlertAcknowledgeUndone,
                format!("{} put back as open: {}", who(actor), a.text),
                &a,
            );
        }
        Ok(self.acknowledged())
    }

    /// Drops acknowledged alerts that are over, so that they show again the next time.
    pub fn alerts_over(&self, keys: &[String]) {
        self.drop_alerts(|a| keys.contains(&a.key));
    }

    /// Drops what was acknowledged about a machine that left the site (its fingerprint, or its
    /// Launcher's machine ID).
    pub(super) fn forget_alerts_of(&self, machine: &str) {
        self.drop_alerts(|a| {
            // `<kind>:<machine>:…`, or `cloud:<machine>/<job>:…`.
            let of = a.key.split(':').nth(1).unwrap_or_default();
            of.split('/').next() == Some(machine)
        });
    }

    fn drop_alerts(&self, gone: impl Fn(&AcknowledgedAlert) -> bool) {
        match lock(&self.acknowledged).take(gone) {
            Ok(out) if out.is_empty() => return,
            Ok(out) => {
                for a in out {
                    tracing::debug!(key = %a.key, "an acknowledged alert is over");
                }
            }
            Err(e) => {
                tracing::error!("writing the acknowledged alerts: {e}");
                return;
            }
        }
        self.changed([SitePart::Alerts, SitePart::Devices]);
    }

    fn alert_done(
        &self,
        actor: &Actor,
        action: &str,
        a: &AcknowledgedAlert,
        error: Option<&ApiError>,
    ) {
        self.audit(
            actor,
            action,
            &json!({"alert": a.key, "text": a.text, "machine": a.machine}),
            error.map(|e| e.message.as_str()),
        );
    }

    /// Says it in the site's events, and that the list and the devices' counts changed.
    fn alert_said(&self, name: SiteEventName, text: String, a: &AcknowledgedAlert) {
        let mut e = events::ours(name, text);
        if let Some(m) = &a.machine {
            e.text = format!("{} ({m})", e.text);
        }
        e.machine = a.machine.clone();
        e.detail = json!({"key": a.key});
        self.emit(vec![e], [SitePart::Alerts, SitePart::Devices]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("vesper-ack-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    fn site(data: &Path) -> Arc<Site> {
        let (tx, _) = broadcast::channel(64);
        Site::load(data, "Booth", SiteConfig::off(), tx).expect("loads")
    }

    fn server_machine(s: &Site) -> Actor {
        s.actor(&Access::Local, "127.0.0.1".parse().unwrap())
    }

    fn want(key: &str, text: &str) -> AcknowledgeAlert {
        AcknowledgeAlert {
            key: key.into(),
            text: text.into(),
            machine: Some("Chapel Box".into()),
        }
    }

    fn keys(l: &[AcknowledgedAlert]) -> Vec<&str> {
        l.iter().map(|a| a.key.as_str()).collect()
    }

    #[test]
    fn kept_over_a_restart_with_who_and_when() {
        let data = temp("kept");
        let s = site(&data);
        let me = server_machine(&s);
        s.acknowledge(&me, want("stopped:m-1:cantor", "Cantor\n has stopped."))
            .expect("acknowledged");
        let l = s
            .acknowledge(&me, want("restore:r-7", "A restore failed."))
            .expect("acknowledged");
        assert_eq!(keys(&l), ["restore:r-7", "stopped:m-1:cantor"]);
        assert_eq!(l[1].text, "Cantor has stopped.", "one line");
        assert_eq!(l[1].machine.as_deref(), Some("Chapel Box"));
        assert_eq!(l[1].by, "The server's own PC");
        assert!(l[1].at.ends_with('Z'), "{}", l[1].at);
        let said = s.recent_events(1);
        assert_eq!(said[0].name, "alert_acknowledged");
        assert_eq!(
            said[0].text,
            "The server's own PC acknowledged: A restore failed. (Chapel Box)"
        );

        // Twice is once, and the first stays.
        let again = s
            .acknowledge(&me, want("restore:r-7", "Other words."))
            .expect("no mistake");
        assert_eq!(again, l);
        drop(s);

        let s = site(&data);
        assert_eq!(s.acknowledged(), l);
        let left = s.undo_acknowledge(&me, "restore:r-7").expect("undone");
        assert_eq!(keys(&left), ["stopped:m-1:cantor"]);
        assert_eq!(s.recent_events(1)[0].name, "alert_acknowledge_undone");
        // Gone already: nothing to undo, and no mistake.
        assert_eq!(s.undo_acknowledge(&me, "restore:r-7").unwrap(), left);
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn only_admins_and_only_alerts() {
        let data = temp("admins");
        let s = site(&data);
        let mut operator = server_machine(&s);
        operator.role = Some(Role::Operator);
        let w = want("restore:r-7", "A restore failed.");
        let e = s.acknowledge(&operator, w.clone()).unwrap_err();
        assert_eq!(e.code, ErrorCode::Forbidden);
        let me = server_machine(&s);
        s.acknowledge(&me, w).unwrap();
        let e = s.undo_acknowledge(&operator, "restore:r-7").unwrap_err();
        assert_eq!(e.code, ErrorCode::Forbidden);
        let long = format!("restore:{}", "x".repeat(KEY_MAX));
        for (key, text) in [
            ("join:7", "A device waits."),
            ("restore", "No kind."),
            ("restore:r-8", " \n"),
            (long.as_str(), "Too long."),
        ] {
            let e = s.acknowledge(&me, want(key, text)).unwrap_err();
            assert_eq!(e.code, ErrorCode::BadRequest, "{key}");
        }
        assert_eq!(s.acknowledged().len(), 1);
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn what_is_over_or_left_the_site_is_dropped() {
        let data = temp("over");
        let s = site(&data);
        let me = server_machine(&s);
        for key in [
            "problem:ab:clock_unlocked:warning",
            "offline:ab:2026-12-30T09:00:00Z",
            "cloud:ab/library:late",
            "fault:cd:Sound desk:error:crashed",
            "stopped:m-1:cantor",
        ] {
            s.acknowledge(&me, want(key, "Something.")).unwrap();
        }
        s.forget_alerts_of("ab");
        let left = ["stopped:m-1:cantor", "fault:cd:Sound desk:error:crashed"];
        assert_eq!(keys(&s.acknowledged()), left);
        s.alerts_over(&["stopped:m-1:cantor".into()]);
        assert_eq!(keys(&s.acknowledged()), left[1..]);
        assert_eq!(site(&data).acknowledged(), s.acknowledged());
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn bounded_and_a_damaged_file_starts_afresh() {
        let data = temp("bounded");
        let machine = data.join("machine");
        std::fs::create_dir_all(&machine).unwrap();
        let mut a = Acknowledged::load(&machine);
        let n = |i: usize| AcknowledgedAlert {
            key: format!("restore:{i}"),
            text: "A restore failed.".into(),
            machine: None,
            by: "Booth".into(),
            at: "2026-12-30T09:00:00Z".into(),
        };
        a.put((0..MOST).map(n).collect()).unwrap();
        assert!(a.add(n(MOST)).unwrap());
        assert_eq!(a.list.len(), MOST);
        assert_eq!(a.list[0].key, "restore:1", "the oldest went");

        std::fs::write(machine.join("acknowledged.json"), "[{").unwrap();
        assert!(Acknowledged::load(&machine).list.is_empty());
        let aside = std::fs::read_dir(&machine)
            .unwrap()
            .filter_map(|e| e.unwrap().file_name().into_string().ok())
            .any(|f| f.starts_with("acknowledged.json.damaged-"));
        assert!(aside, "kept aside");
        let _ = std::fs::remove_dir_all(&data);
    }
}
