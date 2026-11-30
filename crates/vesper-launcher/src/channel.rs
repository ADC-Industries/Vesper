//! The site's update channel (on the site's Vesper server, `/api/v1/updates/…`): the Launcher
//! reports its status there and gets back the actions queued for it in Oriel, and downloads
//! the packages it is told to install. A pull: the machine needs no inbound port.

use crate::config::ChannelConfig;
use crate::launcher::{Launcher, LauncherError};
use crate::package::same_version;
use protocol::{LauncherAction, LauncherActions, LauncherReport, UpdateOutcome, UpdatePackage};
use std::sync::Arc;
use std::time::Duration;

const TIMEOUT: Duration = Duration::from_secs(10);
/// A download may take a while on a slow LAN (per read, not in total).
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(60);

/// A client of the site's channel.
#[derive(Clone)]
pub struct Channel {
    /// The site's server.
    pub url: String,
    token: Option<String>,
}

impl Channel {
    /// For a configured channel.
    pub fn new(c: &ChannelConfig) -> Self {
        Channel {
            url: c.url.trim_end_matches('/').to_string(),
            token: c.token.clone(),
        }
    }

    fn auth(&self) -> Option<String> {
        self.token.as_ref().map(|t| format!("Bearer {t}"))
    }

    fn call(&self, method: &str, path: &str, body: Option<&[u8]>) -> anyhow::Result<Vec<u8>> {
        let (status, body) = self.call_status(method, path, body)?;
        anyhow::ensure!(
            (200..300).contains(&status),
            "the site's server answered {status} to {method} {path}: {}",
            String::from_utf8_lossy(&body).trim()
        );
        Ok(body)
    }

    /// [`Channel::call`]'s answer as it came: its status and body.
    fn call_status(
        &self,
        method: &str,
        path: &str,
        body: Option<&[u8]>,
    ) -> anyhow::Result<(u16, Vec<u8>)> {
        let auth = self.auth();
        let mut headers = vec![("Content-Type", "application/json")];
        if let Some(a) = &auth {
            headers.push(("Authorization", a));
        }
        let r = crate::http::request(
            method,
            &format!("{}/api/v1{path}", self.url),
            &headers,
            body,
            TIMEOUT,
        )?;
        Ok((r.status, r.body))
    }

    /// Reports; the actions queued for this machine.
    pub fn report(&self, r: &LauncherReport) -> anyhow::Result<Vec<LauncherAction>> {
        let body = serde_json::to_vec(r)?;
        let b = self.call(
            "PUT",
            &format!("/updates/launchers/{}", r.machine_id),
            Some(&body),
        )?;
        Ok(serde_json::from_slice::<LauncherActions>(&b)?.actions)
    }

    /// A join code for this machine's display box (its IDN Node), made by the site's server
    /// (`POST /updates/launchers/{machine}/join-code`, with this machine's Launcher key; a
    /// server of an earlier release, which doesn't know that path, is asked at its name from
    /// before, `…/idn-join`).
    ///
    /// An earlier server refuses the new path before routing it: it lets a Launcher key reach
    /// only the routes it knows, so the answer is 401 (not paired), not 404 or 405 (R9 X1-2).
    /// So 401, 404 and 405 here are each asked once more at the old name, never in a loop; a
    /// key the server really refuses fails there too, with both answers in the error.
    pub fn join_code(&self, machine: &str) -> anyhow::Result<protocol::LauncherJoinCode> {
        let path = format!("/updates/launchers/{machine}/join-code");
        let b = match self.call_status("POST", &path, Some(b"{}"))? {
            (s, b) if (200..300).contains(&s) => b,
            (first @ (401 | 404 | 405), first_body) => {
                let old = format!("/updates/launchers/{machine}/idn-join");
                match self.call_status("POST", &old, Some(b"{}"))? {
                    (s, b) if (200..300).contains(&s) => b,
                    (s, b) => anyhow::bail!(
                        "the site's server answered {first} to POST {path} ({}) and {s} to POST {old} ({}){}",
                        String::from_utf8_lossy(&first_body).trim(),
                        String::from_utf8_lossy(&b).trim(),
                        if first == 401 && s == 401 {
                            ": it doesn't accept this machine's Launcher key (join the site again from the Launcher)"
                        } else {
                            ""
                        }
                    ),
                }
            }
            (s, b) => anyhow::bail!(
                "the site's server answered {s} to POST {path}: {}",
                String::from_utf8_lossy(&b).trim()
            ),
        };
        Ok(serde_json::from_slice(&b)?)
    }

    /// The id of the site the server runs (`GET /api/v1/server`'s `siteId`); `None` when it
    /// runs none, is of an earlier release or doesn't answer.
    pub fn site_id(&self) -> Option<String> {
        let b = self.call("GET", "/server", None).ok()?;
        let v: serde_json::Value = serde_json::from_slice(&b).ok()?;
        v.get("siteId")?
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    }

    /// The channel's packages.
    pub fn packages(&self) -> anyhow::Result<Vec<UpdatePackage>> {
        Ok(serde_json::from_slice(&self.call(
            "GET",
            "/updates/packages",
            None,
        )?)?)
    }

    /// Downloads a package and its signature into the Launcher's store (verified there). The
    /// download is kept in the state folder's `downloads/` when it stops (the connection
    /// dropped, cancelled), and the next try carries on from there; its progress is reported
    /// ([`Launcher::download_progress`]).
    pub fn fetch(&self, l: &Launcher, p: &UpdatePackage) -> Result<(), LauncherError> {
        let io = |e: anyhow::Error| LauncherError::Io(format!("download failed: {e}"));
        let sig = self
            .call(
                "GET",
                &format!("/updates/packages/{}/signature", p.id),
                None,
            )
            .map_err(io)?;
        let sig = String::from_utf8(sig).map_err(|e| LauncherError::Io(e.to_string()))?;
        let part = partial_path(l, &format!("site-{}-{}", p.product, p.version));
        if let Some(d) = part.parent() {
            std::fs::create_dir_all(d).map_err(|e| LauncherError::Io(e.to_string()))?;
        }
        let auth = self.auth();
        let headers: Vec<(&str, &str)> =
            auth.iter().map(|a| ("Authorization", a.as_str())).collect();
        crate::http::download_resume(
            &format!("{}/api/v1/updates/packages/{}/file", self.url, p.id),
            &headers,
            &part,
            DOWNLOAD_TIMEOUT,
            &mut |n, t| l.download_progress(&p.product, n, t.or(Some(p.size))),
        )
        .map_err(io)?;
        let r = l.add_package(&part, &p.file_name, &sig).map(|_| ());
        // Stored (or refused: the next try starts over).
        let _ = std::fs::remove_file(&part);
        r
    }
}

/// Where a download is kept while it isn't finished (`downloads/<name>.part`).
pub(crate) fn partial_path(l: &Launcher, name: &str) -> std::path::PathBuf {
    let safe: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '~') {
                c
            } else {
                '_'
            }
        })
        .collect();
    l.config()
        .state_dir
        .join("downloads")
        .join(format!("{safe}.part"))
}

/// Runs an action: an update installs the stored package, downloading it from the channel
/// first when it isn't stored yet. The package of the version installed now (for an update)
/// or of the previous one (a rollback) is downloaded too when the channel has it and it isn't
/// stored (a version installed outside the Launcher), so the Launcher can go back to it.
pub async fn run_action(
    l: &Arc<Launcher>,
    a: &LauncherAction,
) -> Result<UpdateOutcome, LauncherError> {
    match a {
        LauncherAction::Rollback { product } => {
            if let Some(prev) = l.installed(product).previous {
                keep_package(l, product, &prev).await;
            }
            l.rollback(product).await
        }
        LauncherAction::Update { product, version } => {
            l.newer_than_installed(product, version)?;
            let version = fetch(l, product, version).await?;
            update_fetched(l, product, &version).await
        }
        LauncherAction::Install { product, version } => {
            // Added already (a second "Add app" queued before the first ran): nothing to do,
            // and not a failure of the installed product.
            if let Some(cur) = l.installed(product).version
                && l.products().iter().any(|p| &p.product == product)
            {
                return Ok(UpdateOutcome {
                    from: Some(cur.clone()),
                    to: cur,
                    result: protocol::UpdateResult::Installed,
                    message: format!(
                        "{} is already installed here",
                        vesper_releases::github::product_name(product)
                    ),
                    at: crate::launcher::now(),
                });
            }
            l.clear_failed_add(product);
            let failed = |message: String| UpdateOutcome {
                from: None,
                to: version.clone(),
                result: protocol::UpdateResult::Failed,
                message,
                at: crate::launcher::now(),
            };
            let added = match crate::github::prepare_add(l, product) {
                Ok(a) => a,
                Err(e) => {
                    l.record_failed_add(product, failed(e.to_string()));
                    return Err(e);
                }
            };
            let r = async {
                let version = fetch(l, product, version).await?;
                update_fetched(l, product, &version).await
            }
            .await;
            if added && !matches!(&r, Ok(o) if o.result == protocol::UpdateResult::Installed) {
                l.forget_added(product);
            }
            // Reported with its reason (a product whose first install failed isn't managed
            // here any more, so its own outcome isn't).
            match &r {
                Ok(o) if o.result != protocol::UpdateResult::Installed => {
                    l.record_failed_add(product, o.clone())
                }
                Err(e) => l.record_failed_add(product, failed(e.to_string())),
                Ok(_) => {}
            }
            r
        }
        LauncherAction::Unknown => Err(LauncherError::Invalid(
            "an action of a newer Vesper server this Launcher doesn't know: update the Launcher"
                .into(),
        )),
    }
}

async fn update_fetched(
    l: &Arc<Launcher>,
    product: &str,
    version: &str,
) -> Result<UpdateOutcome, LauncherError> {
    fetch_needed(l, product, version).await;
    if let Some(cur) = l.installed(product).version {
        keep_package(l, product, &cur).await;
    }
    l.update(product, version).await
}

/// Makes sure `product` `version` is in the Launcher's store: stored already, else downloaded
/// from the site's channel, else (no channel, the channel doesn't have it or can't be reached)
/// from GitHub when checking it is on. The version as stored (a GitHub release's version is
/// the signed one there).
async fn fetch(l: &Arc<Launcher>, product: &str, version: &str) -> Result<String, LauncherError> {
    if let Some(v) = l.stored_version(product, version) {
        return Ok(v);
    }
    let source = l.source_for(product);
    if source == crate::machine::Source::File {
        return Err(LauncherError::Invalid(format!(
            "no package of {product} {version} was given to the Launcher"
        )));
    }
    let (l2, product2, version2) = (l.clone(), product.to_string(), version.to_string());
    tokio::task::spawn_blocking(move || {
        let from_channel = match l2.channel() {
            _ if source == crate::machine::Source::Internet => Err(LauncherError::Invalid(
                "installing from the internet only".into(),
            )),
            None => Err(LauncherError::Invalid(format!(
                "{product2} {version2} isn't stored here and no update channel is configured"
            ))),
            Some(c) => c
                .packages()
                .map_err(|e| LauncherError::Io(e.to_string()))
                .and_then(|pkgs| {
                    // The channel's package as signed (`0.3.8~beta23` for a tag's
                    // `0.3.8-beta23`).
                    let p = pkgs
                        .iter()
                        .find(|p| {
                            p.product == product2
                                && same_version(&p.version, &version2)
                                && p.platform == l2.platform()
                        })
                        .ok_or_else(|| {
                            LauncherError::Invalid(format!(
                                "the site's update channel has no {product2} {version2} for {}",
                                l2.platform()
                            ))
                        })?;
                    c.fetch(&l2, p).map(|()| p.version.clone())
                }),
        };
        match from_channel {
            Ok(v) => Ok(v),
            // A refused package stays refused: never fetched again elsewhere.
            Err(e @ LauncherError::Signature(_)) => Err(e),
            Err(e) if l2.config().github.enabled && source != crate::machine::Source::Site => {
                tracing::info!("{product2} {version2}: {e}; trying GitHub");
                l2.fetch_from_github(&product2, &version2)
                    .map_err(|g| match g {
                        LauncherError::Signature(m) => LauncherError::Signature(m),
                        g => LauncherError::Io(format!("{e}; GitHub: {g}")),
                    })
            }
            Err(e) => Err(e),
        }
    })
    .await
    .map_err(|e| LauncherError::Io(e.to_string()))?
}

/// Downloads from the site's channel the packages of other products `product` `version`'s
/// package needs at a version not installed here (the newest meeting each bound), so they are
/// installed with it in one dpkg run (best effort: without them, the update is refused saying
/// what it needs).
async fn fetch_needed(l: &Arc<Launcher>, product: &str, version: &str) {
    let (Ok(p), Some(pkg)) = (l.product(product), l.stored_package(product, version)) else {
        return;
    };
    let l2 = l.clone();
    let r = tokio::task::spawn_blocking(move || -> Result<(), String> {
        let needs = l2.deb_needs(&p, &pkg)?;
        let needs: Vec<_> = needs
            .into_iter()
            .filter(|(name, bound)| l2.stored_meeting(name, bound.as_ref()).is_none())
            .collect();
        if needs.is_empty() {
            return Ok(());
        }
        let c = l2.channel().ok_or("no update channel")?;
        let pkgs = c.packages().map_err(|e| e.to_string())?;
        for (name, bound) in needs {
            let best = pkgs
                .iter()
                .filter(|c| c.product == name && c.platform == l2.platform())
                .filter(|c| {
                    bound
                        .as_ref()
                        .is_none_or(|(op, v)| crate::install::satisfies(&c.version, op, v))
                })
                .max_by(|a, b| crate::package::compare_versions(&a.version, &b.version));
            if let Some(b) = best {
                c.fetch(&l2, b).map_err(|e| e.to_string())?;
                tracing::info!(
                    "{name} {}: downloaded, to install with {}",
                    b.version,
                    p.product
                );
            }
        }
        Ok(())
    })
    .await;
    match r {
        Ok(Ok(())) => {}
        Ok(Err(e)) => tracing::warn!("{product} {version}: the packages it needs: {e}"),
        Err(e) => tracing::warn!("{e}"),
    }
}

/// Downloads `product` `version` from the site's channel when it isn't stored and the channel
/// has it (best effort: without it, that version can't be gone back to).
async fn keep_package(l: &Arc<Launcher>, product: &str, version: &str) {
    if l.stored_package(product, version).is_some() {
        return;
    }
    let Some(c) = l.channel() else { return };
    let (l2, product2, version2) = (l.clone(), product.to_string(), version.to_string());
    let r = tokio::task::spawn_blocking(move || {
        let pkgs = c.packages().map_err(|e| LauncherError::Io(e.to_string()))?;
        match pkgs.iter().find(|p| {
            p.product == product2
                && same_version(&p.version, &version2)
                && p.platform == l2.platform()
        }) {
            Some(p) => c.fetch(&l2, p).map(|()| true),
            None => Ok(false),
        }
    })
    .await;
    match r {
        Ok(Ok(true)) => tracing::info!("{product} {version}: downloaded, to go back to"),
        Ok(Ok(false)) => {}
        Ok(Err(e)) => tracing::warn!("{product} {version}: can't download it to go back to: {e}"),
        Err(e) => tracing::warn!("{e}"),
    }
}

/// One report to the channel `c`, then its package list, each on its own: a report the
/// server refuses (one of an earlier release that doesn't know a value in it) is noted as the
/// report's problem, and the channel's newer versions are still offered. The actions queued
/// for this machine, or why the report failed.
pub fn report_once(c: &Channel, l: &Launcher) -> anyhow::Result<Vec<LauncherAction>> {
    let r = c.report(&l.report());
    let newer = c.packages().ok().map(|p| l.newer(&p));
    let found = newer.is_some();
    l.reported(r.as_ref().err().map(|e| e.to_string()), newer);
    if found {
        l.note_check("site", None);
    }
    r
}

/// Reports to the channel every `interval_secs` (and right after each action, and as soon as
/// the machine joined a site), running the actions it gets back, and notes the newer versions
/// the channel has; health checks run every `check_interval_secs`. The channel is the site
/// joined in the wizard (with this machine's Launcher key), else the configuration file's.
/// Never returns.
pub async fn run(l: Arc<Launcher>) {
    let check = Duration::from_secs(l.config().check_interval_secs.max(1));
    let report_every = Duration::from_secs(
        l.config()
            .channel
            .as_ref()
            .map_or(30, |c| c.interval_secs.max(1)),
    );
    let mut last_report: Option<std::time::Instant> = None;
    let mut last_url: Option<String> = None;
    loop {
        l.check().await;
        // No church server (or none for a long time): GitHub, when a check is due.
        let l2 = l.clone();
        tokio::spawn(async move { l2.check_github().await });
        // The machine's chosen roles (a run at a time, in the background: a join can wait).
        let l2 = l.clone();
        tokio::spawn(async move { l2.act_on_roles().await });
        // Updates installed by themselves, when the settings say so (a pass at a time).
        let l2 = l.clone();
        tokio::spawn(async move { l2.auto_update().await });
        let channel = l.channel();
        if channel.as_ref().map(|c| &c.url) != last_url.as_ref() {
            // Joined (or left) meanwhile: report at once.
            last_url = channel.as_ref().map(|c| c.url.clone());
            last_report = None;
        }
        if let Some(c) = &channel
            && last_report.is_none_or(|t| t.elapsed() >= report_every)
        {
            last_report = Some(std::time::Instant::now());
            let (c2, l2) = (c.clone(), l.clone());
            let actions = tokio::task::spawn_blocking(move || report_once(&c2, &l2)).await;
            match actions {
                Ok(Ok(actions)) => {
                    for a in &actions {
                        match run_action(&l, a).await {
                            Ok(o) => tracing::info!("{a:?}: {:?} {}", o.result, o.message),
                            Err(e) => {
                                tracing::warn!("{a:?}: {e}");
                                if let LauncherAction::Update { product, version }
                                | LauncherAction::Install { product, version } = a
                                {
                                    l.record_failure(product, version, &e.to_string());
                                }
                            }
                        }
                    }
                    if !actions.is_empty() {
                        // Report the outcome straight away.
                        last_report = None;
                        continue;
                    }
                }
                Ok(Err(e)) => tracing::warn!("can't report to the site's update channel: {e}"),
                Err(e) => tracing::warn!("{e}"),
            }
        }
        tokio::time::sleep(check.min(report_every)).await;
    }
}
