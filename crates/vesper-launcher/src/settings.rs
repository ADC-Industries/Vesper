//! The Launcher's settings (the window's This PC tab), kept in the state folder's
//! `settings.json` and applied by the Launcher's own loops:
//!
//! - **`autoRestart`** (on by default): a product the Launcher runs itself (a folder install,
//!   [`crate::install::Supervisor`]) is started again when it stops by itself. Products the
//!   system runs (a `.deb`'s systemd unit, an installer's scheduled task) keep their service
//!   manager's own policy.
//! - **`updates`**: when updates found (the site's channel, or GitHub without a church server)
//!   are installed: `ask` (the default, as before: someone presses Update, or Oriel sends it),
//!   `nightly` (by itself between 2:00 and 3:00 at night, this PC's time) or `asSoon` (as soon
//!   as found). Each version is tried by itself once; one that fails is left for a person.
//!   When the site turned "Local control of updates" off ([`crate::local`]), this setting does
//!   nothing: updates are started from Vesper Site Manager.
//! - **`trayAtLogin`** (on by default): the tray icon starts when someone signs in. Its
//!   autostart entry stays installed (Windows: the installer's `Run` value; Linux: the
//!   package's XDG autostart file); started from there (`--autostart`) the tray asks the
//!   Launcher and quits at once when this is off. The Launcher service itself always starts.
//! - **`releaseChannel`** (not set by default): which of Vesper's releases on GitHub this PC
//!   takes when it looks there itself, `stable` or `beta` (GitHub's pre-releases too). Once
//!   set it takes precedence over the configuration file's `github.channel` (which a beta
//!   release's packages start on `beta`); applied to the next check at once. Going back to
//!   stable never downgrades: only versions newer than the installed one are offered. A PC in a
//!   site takes what the site's update channel has (the server's own GitHub setting, Oriel ›
//!   Vesper Site Manager › Devices, decides what comes into it); this setting applies when the Launcher
//!   checks GitHub itself (no church server, or none reached for a day), to "Add app" and to
//!   the installs from the internet.
//!
//! - An app a newer Launcher ticks for a PC with the server (Vesper Site Manager on a PC set up
//!   before it) follows `updates` too: installed by itself at night or as soon as found, never
//!   with `ask` or when the site manages this PC's updates (then someone adds it: Add or remove
//!   products, or "Add app" in Vesper Site Manager; [`Launcher::app_by_itself_due`]).
//!
//! Also here: the name for this PC ([`clean_machine_name`]).

use crate::launcher::{Launcher, LauncherError, lock};
use protocol::ReleaseChannel;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

/// The hour (this PC's time) the `nightly` updates are installed in.
pub const NIGHTLY_HOUR: u32 = 2;

/// The longest name for this PC (as the site's name).
pub const MACHINE_NAME_MAX: usize = 60;

/// When updates are installed ([`Settings::updates`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum UpdateWhen {
    /// Only when someone presses Update (or Oriel sends it): the Launcher's behaviour before
    /// this setting.
    #[default]
    Ask,
    /// By itself at night ([`NIGHTLY_HOUR`]).
    Nightly,
    /// As soon as found.
    AsSoon,
}

/// `settings.json`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    /// Start a product the Launcher runs again when it stops by itself.
    #[serde(default = "yes")]
    pub auto_restart: bool,
    /// When updates are installed.
    #[serde(default)]
    pub updates: UpdateWhen,
    /// The tray icon starts at sign-in.
    #[serde(default = "yes")]
    pub tray_at_login: bool,
    /// Which releases on GitHub (`None`: the configuration file's `github.channel`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release_channel: Option<ReleaseChannel>,
}

fn yes() -> bool {
    true
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            auto_restart: true,
            updates: UpdateWhen::Ask,
            tray_at_login: true,
            release_channel: None,
        }
    }
}

/// What `PUT /launcher/v1/settings` takes: the settings to change.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SettingsChange {
    /// [`Settings::auto_restart`].
    #[serde(default)]
    pub auto_restart: Option<bool>,
    /// [`Settings::updates`].
    #[serde(default)]
    pub updates: Option<UpdateWhen>,
    /// [`Settings::tray_at_login`].
    #[serde(default)]
    pub tray_at_login: Option<bool>,
    /// [`Settings::release_channel`].
    #[serde(default)]
    pub release_channel: Option<ReleaseChannel>,
}

impl Settings {
    /// These settings with `c` applied.
    pub fn with(&self, c: &SettingsChange) -> Settings {
        Settings {
            auto_restart: c.auto_restart.unwrap_or(self.auto_restart),
            updates: c.updates.unwrap_or(self.updates),
            tray_at_login: c.tray_at_login.unwrap_or(self.tray_at_login),
            release_channel: c.release_channel.or(self.release_channel),
        }
    }
}

/// The release channel in use (`Overview::release_channel`): the setting's, else the
/// configuration file's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReleaseChannelView {
    /// `stable` or `beta`.
    pub channel: ReleaseChannel,
    /// Where it comes from: `settings` (chosen in This PC) or `config` (the configuration
    /// file's `github.channel`, or its default, stable).
    pub from: &'static str,
}

/// The release channel of `settings` over the configuration file's `config`.
pub fn release_channel(settings: &Settings, config: ReleaseChannel) -> ReleaseChannelView {
    match settings.release_channel {
        Some(channel) => ReleaseChannelView {
            channel,
            from: "settings",
        },
        None => ReleaseChannelView {
            channel: config,
            from: "config",
        },
    }
}

/// The state folder's `settings.json`.
pub fn path(state: &Path) -> PathBuf {
    state.join("settings.json")
}

/// Whether the updates found are installed by themselves now: `nightly` once a night, in the
/// hour [`NIGHTLY_HOUR`] (`hour`, `day`: this PC's time now; `last_night`: the day it last
/// did), `asSoon` always.
pub fn auto_update_due(
    when: UpdateWhen,
    hour: u32,
    day: chrono::NaiveDate,
    last_night: Option<chrono::NaiveDate>,
) -> bool {
    match when {
        UpdateWhen::Ask => false,
        UpdateWhen::AsSoon => true,
        UpdateWhen::Nightly => hour == NIGHTLY_HOUR && last_night != Some(day),
    }
}

/// A name for this PC as typed: trimmed, 1 to [`MACHINE_NAME_MAX`] characters, no control
/// characters (as the site's name).
pub fn clean_machine_name(name: &str) -> Result<String, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("the name for this PC is empty".into());
    }
    if name.chars().count() > MACHINE_NAME_MAX {
        return Err(format!(
            "the name for this PC is at most {MACHINE_NAME_MAX} characters"
        ));
    }
    if name.chars().any(char::is_control) {
        return Err("the name for this PC has a control character (a line break, a tab)".into());
    }
    Ok(name.to_owned())
}

/// "Check for updates" runs at most this often.
pub const CHECK_EVERY: Duration = Duration::from_secs(60);

/// A check for updates (`POST /launcher/v1/check`, `Overview::last_check`).
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckView {
    /// When (RFC 3339).
    pub at: String,
    /// What was asked: `site` (the site's channel), `github`, both (`site+github`: no report
    /// reached the site's server for a long time), or `none`.
    pub source: String,
    /// What went wrong, for people.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
    /// The updates for this machine as of then, by product.
    pub found: BTreeMap<String, String>,
}

/// What "Check for updates" did.
pub enum CheckNow {
    /// Checked: what it found.
    Checked(CheckView),
    /// Checked less than [`CHECK_EVERY`] ago: try again in `wait_secs`; the last check.
    TooSoon {
        /// Seconds until it may run again.
        wait_secs: u64,
        /// The last check.
        last: Option<CheckView>,
    },
}

impl Launcher {
    /// The settings.
    pub fn settings(&self) -> Settings {
        lock(&self.settings).clone()
    }

    /// Which releases on GitHub this PC takes ([`Settings::release_channel`] over the
    /// configuration file's `github.channel`), and where that comes from.
    pub fn release_channel_view(&self) -> ReleaseChannelView {
        release_channel(&lock(&self.settings), self.config().github.channel)
    }

    /// Which releases on GitHub this PC takes.
    pub fn release_channel(&self) -> ReleaseChannel {
        self.release_channel_view().channel
    }

    /// Changes the settings (saved in `settings.json`, applied from now on). A change of the
    /// release channel makes the next GitHub check due at once (the report loop's, or
    /// [`Launcher::check_github`]) and forgets what the last one found.
    pub fn set_settings(&self, c: &SettingsChange) -> Result<Settings, LauncherError> {
        let mut s = lock(&self.settings);
        let next = s.with(c);
        let cfg_channel = self.config().github.channel;
        let (was, now) = (
            release_channel(&s, cfg_channel).channel,
            release_channel(&next, cfg_channel).channel,
        );
        crate::setup::write(&path(&self.config().state_dir), &next, false)
            .map_err(|e| LauncherError::Io(e.to_string()))?;
        self.auto_restart
            .store(next.auto_restart, Ordering::Relaxed);
        if next.updates != s.updates {
            tracing::info!(updates = ?next.updates, "updates are installed: {:?} from now on", next.updates);
        }
        *s = next.clone();
        drop(s);
        if was != now {
            tracing::info!("releases on GitHub: {now:?} from now on");
            self.direct.channel_changed();
        }
        Ok(next)
    }

    /// Notes a check for updates (from `source`), with what it found.
    pub(crate) fn note_check(&self, source: &str, problem: Option<String>) {
        *lock(&self.last_check) = Some(CheckView {
            at: crate::launcher::now(),
            source: source.into(),
            problem,
            found: self.updates_available(),
        });
    }

    /// "Check for updates": asks the site's channel for its packages now (without reporting:
    /// the report loop picks up Oriel's actions) and, without a church server, GitHub. At most
    /// once every [`CHECK_EVERY`].
    pub async fn check_now(self: &Arc<Self>) -> CheckNow {
        {
            let mut at = lock(&self.check_now_at);
            if let Some(t) = *at
                && t.elapsed() < CHECK_EVERY
            {
                return CheckNow::TooSoon {
                    wait_secs: (CHECK_EVERY - t.elapsed()).as_secs().max(1),
                    last: lock(&self.last_check).clone(),
                };
            }
            *at = Some(Instant::now());
        }
        let mut sources = Vec::new();
        let mut problems = Vec::new();
        if let Some(c) = self.channel() {
            sources.push("site");
            let l = self.clone();
            let r = tokio::task::spawn_blocking(move || c.packages().map(|p| l.newer(&p))).await;
            match r {
                Ok(Ok(newer)) => *lock(&self.available) = newer,
                Ok(Err(e)) => problems.push(format!("the site's server didn't answer: {e}")),
                Err(e) => problems.push(e.to_string()),
            }
        }
        if self.github_direct() {
            sources.push("github");
            if let Some(Some(e)) = self.check_github_now_forced().await {
                problems.push(format!("GitHub didn't answer: {e}"));
            }
        }
        if sources.is_empty() {
            problems.push(
                "this PC isn't in a site and checking GitHub is off: there is nowhere to look"
                    .into(),
            );
        }
        let source = if sources.is_empty() {
            "none".to_string()
        } else {
            sources.join("+")
        };
        self.note_check(&source, (!problems.is_empty()).then(|| problems.join("; ")));
        CheckNow::Checked(lock(&self.last_check).clone().expect("noted just now"))
    }

    /// Whether an app nobody asked for on this PC (a newer Launcher ticks it for a server) may
    /// be installed by itself now: by the same rule as updates, so never while they are held.
    pub(crate) fn app_by_itself_due(&self, now: chrono::NaiveDateTime) -> bool {
        use chrono::Timelike;
        let when = lock(&self.settings).updates;
        if when == UpdateWhen::Ask || !self.local_updates() {
            return false;
        }
        auto_update_due(when, now.hour(), now.date(), *lock(&self.apps_night))
    }

    /// Whether an app a server goes without may be installed by itself now, not in the middle
    /// of a service: at night, as `nightly` updates are, whatever the setting says.
    pub(crate) fn app_night_due(&self, now: chrono::NaiveDateTime) -> bool {
        use chrono::Timelike;
        auto_update_due(
            UpdateWhen::Nightly,
            now.hour(),
            now.date(),
            *lock(&self.apps_night),
        )
    }

    /// Installs the updates found by themselves when the setting says so and it is time
    /// ([`auto_update_due`]); in the report loop's background.
    pub async fn auto_update(self: &Arc<Self>) {
        self.auto_update_at(chrono::Local::now().naive_local())
            .await;
    }

    /// [`Launcher::auto_update`] at `now` (this PC's time): the updates it tried. Each version
    /// is tried once; the Launcher's own update last (it restarts the Launcher).
    pub async fn auto_update_at(
        self: &Arc<Self>,
        now: chrono::NaiveDateTime,
    ) -> Vec<(String, String)> {
        use chrono::Timelike;
        let Ok(_one) = self.auto_busy.try_lock() else {
            return Vec::new();
        };
        let when = lock(&self.settings).updates;
        // The site manages this PC's updates: its own setting does nothing.
        if when != UpdateWhen::Ask && !self.local_updates() {
            return Vec::new();
        }
        let day = now.date();
        if !auto_update_due(when, now.hour(), day, *lock(&self.auto_night)) {
            return Vec::new();
        }
        if when == UpdateWhen::Nightly {
            *lock(&self.auto_night) = Some(day);
        }
        let mut todo: Vec<(String, String)> = {
            let tried = lock(&self.auto_tried);
            self.updates_available()
                .into_iter()
                .filter(|pv| !tried.contains(pv))
                .collect()
        };
        todo.sort_by_key(|(p, _)| self.product(p).is_ok_and(|c| c.is_self));
        for (product, version) in &todo {
            lock(&self.auto_tried).insert((product.clone(), version.clone()));
            tracing::info!("{product} {version}: installing the update by itself ({when:?})");
            let a = protocol::LauncherAction::Update {
                product: product.clone(),
                version: version.clone(),
            };
            match crate::channel::run_action(self, &a).await {
                Ok(o) => tracing::info!("{product} {version}: {:?} {}", o.result, o.message),
                Err(e) => {
                    tracing::warn!("{product} {version}: the update didn't install: {e}");
                    self.record_failure(product, version, &e.to_string());
                }
            }
        }
        todo
    }

    /// A pairing code for the next PC to join this site with ("Setting up another
    /// computer?"): the Vesper server's on this PC (`GET /api/v1/site/pairing-code`). The server
    /// answers that route only to its own machine (a request from loopback is trusted as the
    /// server machine, as the Launcher's own join with that code); the Launcher's API, in turn,
    /// answers only programs on this PC.
    pub async fn next_pc_code(&self) -> Result<protocol::SitePairingCode, LauncherError> {
        self.ask_local_server("GET", "/site/pairing-code", "pairing code")
            .await
    }

    /// A site join code for the next PC when it is another server ("Is it another server?"):
    /// `POST /api/v1/site/join-code` on the Vesper server on this PC, which makes the site's
    /// code (and takes back the earlier ones made there). Authorised as the server machine:
    /// the server takes a request from its own machine (loopback, not from a web page) as the
    /// site's administrator, whatever the site's access level, unless it was started with
    /// `--no-trust-localhost`; then it refuses (`401`), and the code is made in Vesper Site Manager
    /// (New code) instead. The Launcher's API answers only programs on this PC.
    pub async fn next_server_code(&self) -> Result<protocol::JoinCodeInfo, LauncherError> {
        self.ask_local_server("POST", "/site/join-code", "site join code")
            .await
    }

    /// Asks the Vesper server on this PC (loopback, as its own machine) for `what`.
    async fn ask_local_server<T: serde::de::DeserializeOwned + Send + 'static>(
        &self,
        method: &'static str,
        path: &'static str,
        what: &'static str,
    ) -> Result<T, LauncherError> {
        let base = self.local_server().map_err(LauncherError::Invalid)?;
        tokio::task::spawn_blocking(move || {
            let local = vesper_client::Client::new(base);
            let empty = serde_json::json!({});
            let body = (method != "GET").then_some(&empty);
            local.json(method, path, body).map_err(|e| match e {
                vesper_client::ClientError::Unreachable(m) => {
                    LauncherError::Invalid(format!("the server on this PC doesn't answer: {m}"))
                }
                vesper_client::ClientError::Api {
                    status, message, ..
                } => LauncherError::Invalid(format!(
                    "the server on this PC gave no {what} ({status}): {message}"
                )),
                vesper_client::ClientError::Unexpected(m) => LauncherError::Invalid(format!(
                    "the server on this PC answered something unexpected: {m}"
                )),
            })
        })
        .await
        .map_err(|e| LauncherError::Io(e.to_string()))?
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_default_to_the_launchers_behaviour_before_them() {
        let s: Settings = serde_json::from_str("{}").unwrap();
        assert_eq!(s, Settings::default());
        assert!(s.auto_restart && s.tray_at_login);
        assert_eq!(s.updates, UpdateWhen::Ask);
        let c: SettingsChange = serde_json::from_str(r#"{"updates":"nightly"}"#).unwrap();
        let t = s.with(&c);
        assert_eq!(t.updates, UpdateWhen::Nightly);
        assert!(t.auto_restart);
        assert_eq!(
            serde_json::to_value(&t).unwrap(),
            serde_json::json!({"autoRestart": true, "updates": "nightly", "trayAtLogin": true})
        );
        assert!(serde_json::from_str::<SettingsChange>(r#"{"updates":"later"}"#).is_err());
        assert!(serde_json::from_str::<SettingsChange>(r#"{"other":1}"#).is_err());
        assert!(serde_json::from_str::<SettingsChange>(r#"{"releaseChannel":"nightly"}"#).is_err());
    }

    #[test]
    fn the_release_channel_set_here_wins_over_the_configuration_file() {
        let s = Settings::default();
        assert_eq!(
            release_channel(&s, ReleaseChannel::Beta),
            ReleaseChannelView {
                channel: ReleaseChannel::Beta,
                from: "config"
            }
        );
        assert_eq!(
            release_channel(&s, ReleaseChannel::Stable).channel,
            ReleaseChannel::Stable
        );
        let c: SettingsChange = serde_json::from_str(r#"{"releaseChannel":"stable"}"#).unwrap();
        let t = s.with(&c);
        assert_eq!(
            release_channel(&t, ReleaseChannel::Beta),
            ReleaseChannelView {
                channel: ReleaseChannel::Stable,
                from: "settings"
            }
        );
        assert_eq!(
            serde_json::to_value(&t).unwrap()["releaseChannel"],
            serde_json::json!("stable")
        );
        // Another change keeps it.
        let u = t.with(&serde_json::from_str(r#"{"updates":"asSoon"}"#).unwrap());
        assert_eq!(u.release_channel, Some(ReleaseChannel::Stable));
        let b = u.with(&serde_json::from_str(r#"{"releaseChannel":"beta"}"#).unwrap());
        assert_eq!(
            release_channel(&b, ReleaseChannel::Stable).channel,
            ReleaseChannel::Beta
        );
    }

    #[test]
    fn nightly_updates_are_due_once_in_their_hour() {
        let d = chrono::NaiveDate::from_ymd_opt(2026, 3, 1).unwrap();
        let e = d.succ_opt().unwrap();
        assert!(!auto_update_due(UpdateWhen::Ask, 2, d, None));
        assert!(auto_update_due(UpdateWhen::AsSoon, 14, d, Some(d)));
        assert!(auto_update_due(UpdateWhen::Nightly, 2, d, None));
        assert!(!auto_update_due(UpdateWhen::Nightly, 2, d, Some(d)));
        assert!(auto_update_due(UpdateWhen::Nightly, 2, e, Some(d)));
        assert!(!auto_update_due(UpdateWhen::Nightly, 3, e, Some(d)));
        assert!(!auto_update_due(UpdateWhen::Nightly, 1, e, None));
    }

    #[test]
    fn names_for_this_pc_are_checked_like_the_sites() {
        assert_eq!(clean_machine_name("  Booth PC ").unwrap(), "Booth PC");
        assert!(clean_machine_name("   ").is_err());
        assert!(clean_machine_name("a\tb").is_err());
        assert!(clean_machine_name(&"x".repeat(60)).is_ok());
        assert!(clean_machine_name(&"é".repeat(61)).is_err());
    }
}
