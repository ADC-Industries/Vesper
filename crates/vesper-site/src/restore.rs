//! A lost server's copies in the cloud, as the site's Site Manager lists, fetches and puts them
//! in place (IDN's `restore/…` and `cloud_backup_restore`): the steps a hosting program makes in
//! order. The order itself, and what is Vesper's own in it, is the server's
//! (`vesper-server`'s `cloud_restore`).
//!
//! All calls block, some for minutes; none is for a request's own thread.

use super::*;
use crate::cloud::{bad, run_cloud, some_text, text_of};
use crate::storage::remote_of;
use idn_site_manager::typed::{CopiesAt, Passphrase, Secret, SignIn};
use protocol::{
    CloudRestoreFound, CloudRestorePlace, CloudRestoreServer, SiteBackupsPut, StorageChange,
    StorageKind, StorageRemoteSet,
};

/// The nightly backups' job in the cloud copies.
pub const BACKUP_JOB: &str = "settings-vesper";
/// How often a job under way is looked at.
const EVERY: Duration = Duration::from_millis(500);
/// The longest wait for a place to be listed.
const LIST: Duration = Duration::from_secs(90);
/// The longest wait for the site's own backup (a few hundred KB) to be fetched and staged.
const STAGE: Duration = Duration::from_secs(300);

/// Why the lost server's site isn't the one running after the restart (IDN's `unused`: the
/// staged site a start set aside), in plain words.
fn not_in_place(unused: &Value) -> String {
    let why = match unused["reason"].as_str().unwrap_or_default() {
        "machines_joined" => " Another computer joined the site before the restart.",
        "too_old" => " The restart came more than a week after the restore.",
        "failed" => " Its files couldn't be put in place.",
        _ => "",
    };
    format!(
        "The lost server's site isn't in place, so its media can't come back.{why} Restore it again."
    )
}

/// How a restore from a cloud copy stands: the one under way, else how the last one ended.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CopyRestore {
    /// It runs.
    pub running: bool,
    /// Why it failed (empty: it didn't).
    pub error: String,
    /// Files that didn't come.
    pub left: Vec<String>,
    /// Library items here, of [`CopyRestore::items`].
    pub items_here: u64,
    /// Library items.
    pub items: u64,
    /// Bytes still to come.
    pub bytes_owed: u64,
}

/// `place` as IDN takes it.
fn copies_at(place: &CloudRestorePlace) -> Result<CopiesAt, ApiError> {
    let given = |v: &Option<String>| v.as_deref().map(str::trim).unwrap_or_default().to_string();
    let some = |s: String| (!s.is_empty()).then_some(s);
    let mut at = CopiesAt {
        folder: place.folder.as_ref().map(|f| f.trim().to_string()),
        ..Default::default()
    };
    match (some(given(&place.recovery)), &place.remote) {
        (Some(_), Some(_)) => {
            return Err(bad("give the recovery file or a place, not both"));
        }
        (Some(file), None) => {
            let pass = place.recovery_passphrase.clone().unwrap_or_default();
            if pass.is_empty() {
                return Err(ApiError::invalid(
                    "recoveryPassphrase",
                    "type the recovery file's passphrase",
                ));
            }
            at.recovery = Some(Secret(file));
            at.passphrase = Some(Passphrase(pass));
            at.name = some(given(&place.location));
        }
        (None, Some(remote)) => at.remote = Some(SignIn(remote_of(remote, false)?)),
        (None, None) => return Err(bad("choose the recovery file, or say where the copies are")),
    }
    Ok(at)
}

/// The servers in a list of copies (`sources.last.copies`), the newest copy first.
fn servers_of(copies: &Value) -> Vec<CloudRestoreServer> {
    let mut all: BTreeMap<String, CloudRestoreServer> = BTreeMap::new();
    for c in copies.as_array().into_iter().flatten() {
        let folder = text_of(&c["machine"]);
        if folder.is_empty() {
            continue;
        }
        let s = all.entry(folder.clone()).or_default();
        s.folder = folder;
        if s.name.is_empty() {
            s.name = text_of(&c["name"]);
        }
        s.newest = s.newest.max(c["newest"].as_u64().unwrap_or(0));
        match c["job"].as_str().unwrap_or_default() {
            BACKUP_JOB => s.backup = true,
            "site" => s.site = true,
            "library" => {
                s.media_files = c["files"].as_u64().unwrap_or(0);
                s.media_bytes = c["bytes"].as_u64().unwrap_or(0);
            }
            _ => {}
        }
    }
    // (A machine without a nightly backup is no server of Vesper's: a camera computer, say.)
    let mut out: Vec<_> = all.into_values().filter(|s| s.backup || s.site).collect();
    out.sort_by(|a, b| b.newest.cmp(&a.newest).then(a.folder.cmp(&b.folder)));
    out
}

/// The restore of `job` in the status's `cloud.restore`, asked for at `since` or later.
fn restore_of(status: &Value, job: &str, since: u64) -> Option<CopyRestore> {
    let ours = |v: &Value| v["job"] == job && v["started"].as_u64().unwrap_or(0) >= since;
    let site = &status["site"];
    let items = |v: &Value, r: &mut CopyRestore| {
        r.items_here = v["items"]["here"].as_u64().unwrap_or(0);
        r.items = v["items"]["of"].as_u64().unwrap_or(0);
        r.bytes_owed = v["items"]["owed_bytes"].as_u64().unwrap_or(0);
    };
    let mut r = CopyRestore::default();
    if ours(&site["running"]) {
        r.running = true;
        items(&site["running"], &mut r);
        return Some(r);
    }
    let last = &site["last"];
    if !ours(last) {
        return None;
    }
    items(last, &mut r);
    r.error = text_of(&last["error"]);
    if r.error.is_empty() && last["stopped"] == true {
        r.error = "it was stopped".into();
    }
    r.left = last["done"]["left"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|l| some_text(&l["file"]).unwrap_or_else(|| text_of(l)))
        .filter(|l| !l.is_empty())
        .collect();
    Some(r)
}

fn late(what: &str) -> ApiError {
    api_err(ErrorCode::Unavailable, what)
}

impl Site {
    /// Runs one of IDN's restore calls as `actor`, audited as `what`.
    fn restore_call(
        &self,
        actor: &Actor,
        what: &str,
        detail: Value,
        cmd: &SiteCommand,
    ) -> Result<Value, ApiError> {
        let r = self
            .require(actor, Role::Admin)
            .and_then(|who| run_cloud(&*self.cloud_handle()?, &who, actor, cmd));
        self.audit(
            actor,
            what,
            &detail,
            r.as_ref().err().map(|e| e.message.as_str()),
        );
        r
    }

    /// One look at a place's copies: IDN's answer (`{sources, take_place, unused}`), not audited.
    /// With no place given, only how the last list and restore went.
    fn list_copies(&self, actor: &Actor, at: &CopiesAt) -> Result<Value, ApiError> {
        let who = self.require(actor, Role::Admin)?;
        let cmd = SiteCommand::RestoreSources {
            act: None,
            at: at.clone(),
            job: None,
            machine: None,
        };
        run_cloud(&*self.cloud_handle()?, &who, actor, &cmd)
    }

    /// The site running knows of no cloud copies, so it isn't the lost one: why, as IDN says.
    fn site_not_in_place(&self) -> ApiError {
        let told = self
            .list_copies(&self.server_actor(), &CopiesAt::default())
            .unwrap_or_default();
        bad(not_in_place(&told["unused"]))
    }

    /// The servers whose copies `place` holds.
    pub fn restore_found(
        &self,
        actor: &Actor,
        place: &CloudRestorePlace,
    ) -> Result<CloudRestoreFound, ApiError> {
        let at = copies_at(place)?;
        let (since, until) = (unix_now(), Instant::now() + LIST);
        loop {
            // Asked again while a list is being made, it starts none; the answer has the last
            // one that ended.
            let v = self.list_copies(actor, &at)?;
            let last = &v["sources"]["last"];
            if last["started"].as_u64().is_some_and(|t| t >= since) {
                if let Some(e) = some_text(&last["error"]) {
                    return Err(late(&e));
                }
                return Ok(CloudRestoreFound {
                    servers: servers_of(&last["copies"]),
                });
            }
            if Instant::now() >= until {
                return Err(late("the storage takes too long to answer: try again"));
            }
            std::thread::sleep(EVERY);
        }
    }

    /// Fetches the lost server's nightly backups into this server's own backup folder, which its
    /// Node must know by now (its cloud job [`BACKUP_JOB`]).
    pub fn restore_backups(
        &self,
        actor: &Actor,
        place: &CloudRestorePlace,
        from: &str,
    ) -> Result<(), ApiError> {
        let at = copies_at(place)?;
        let since = unix_now();
        self.copy_restore(actor, BACKUP_JOB, from, at)?;
        let until = Instant::now() + STAGE;
        loop {
            match self.restore_state(BACKUP_JOB, since)? {
                Some(r) if !r.running => {
                    return if !r.error.is_empty() {
                        Err(late(&r.error))
                    } else if !r.left.is_empty() {
                        Err(late(&format!("not all of it came: {}", r.left.join(", "))))
                    } else {
                        Ok(())
                    };
                }
                _ if Instant::now() >= until => {
                    return Err(late("fetching the backup takes too long: try again"));
                }
                _ => std::thread::sleep(EVERY),
            }
        }
    }

    /// Starts bringing back `job` of the lost server's folder `from`: what is here stays.
    fn copy_restore(
        &self,
        actor: &Actor,
        job: &str,
        from: &str,
        at: CopiesAt,
    ) -> Result<(), ApiError> {
        let cmd = SiteCommand::CloudBackupRestore {
            act: "start".into(),
            job: Some(job.into()),
            machine: None,
            mode: Some("merge".into()),
            as_of: None,
            from: Some(from.into()),
            keep_free: None,
            at,
        };
        self.restore_call(
            actor,
            "restoreCopy",
            json!({"job": job, "from": from}),
            &cmd,
        )
        .map(|_| ())
    }

    /// Brings back `job` of `from` from the site's own backup location (after the restart).
    /// When it was asked for (Unix seconds).
    pub fn restore_job(&self, job: &str, from: &str) -> Result<u64, ApiError> {
        let since = unix_now();
        self.copy_restore(&self.server_actor(), job, from, CopiesAt::default())?;
        Ok(since)
    }

    /// How the restore of `job` asked for at `since` does (`None`: not under way yet).
    pub fn restore_state(&self, job: &str, since: u64) -> Result<Option<CopyRestore>, ApiError> {
        let st = self.cloud_handle()?.restore_status().map_err(from_idn)?;
        Ok(restore_of(&st, job, since))
    }

    /// The lost server's other jobs in the site's own backup location (its recordings).
    pub fn restore_jobs_of(&self, from: &str) -> Result<Vec<String>, ApiError> {
        let c = self.cloud_backup(&self.server_actor())?;
        if c.settings.location.is_empty() {
            return Err(self.site_not_in_place());
        }
        let at = CopiesAt {
            location: Some(c.settings.location),
            folder: Some(c.settings.folder),
            ..Default::default()
        };
        let (since, until) = (unix_now(), Instant::now() + LIST);
        loop {
            let v = self.list_copies(&self.server_actor(), &at)?;
            let last = &v["sources"]["last"];
            if last["started"].as_u64().is_some_and(|t| t >= since) {
                if let Some(e) = some_text(&last["error"]) {
                    return Err(late(&e));
                }
                return Ok(last["copies"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|c| c["machine"] == from)
                    .map(|c| text_of(&c["job"]))
                    .collect());
            }
            if Instant::now() >= until {
                return Err(late("the storage takes too long to answer"));
            }
            std::thread::sleep(EVERY);
        }
    }

    /// Fetches the site's own backup of the lost server and stages it: this server's Site
    /// Manager is that site's at the next start. Refused once other machines are in the site.
    /// `passphrases`: what its backup may open with, tried in turn; the answer is the one that did.
    pub fn restore_site(
        &self,
        actor: &Actor,
        place: &CloudRestorePlace,
        from: &str,
        passphrases: &[String],
        keep: (bool, bool),
    ) -> Result<String, ApiError> {
        let mut r = Err(bad("type the passphrase of the site's backups"));
        for pass in passphrases {
            r = self
                .stage_site(actor, place, from, pass, keep)
                .map(|()| pass.clone());
            match &r {
                Err(e) if e.message.contains("passphrase") => {}
                _ => return r,
            }
        }
        r.map_err(|e| {
            tracing::info!("the lost site's backup doesn't open: {}", e.message);
            bad("The site's own backup didn't open. Type its passphrase: the one typed in Oriel when site backups were turned on.")
        })
    }

    /// [`restore_site`](Self::restore_site) with one passphrase.
    fn stage_site(
        &self,
        actor: &Actor,
        place: &CloudRestorePlace,
        from: &str,
        passphrase: &str,
        keep: (bool, bool),
    ) -> Result<(), ApiError> {
        let mut at = copies_at(place)?;
        // (Beside a recovery file, `passphrase` is that file's.)
        let pass = Some(Passphrase(passphrase.to_string()));
        let backup_passphrase = if at.recovery.is_some() {
            pass
        } else {
            at.passphrase = pass;
            None
        };
        let since = unix_now();
        let cmd = SiteCommand::RestoreTakePlace {
            at: at.clone(),
            from: from.into(),
            as_of: None,
            backup_passphrase,
            keep_api_keys: Some(keep.0),
            keep_login_tokens: Some(keep.1),
        };
        let mut v = self.restore_call(actor, "restoreSite", json!({"from": from}), &cmd)?;
        let until = Instant::now() + STAGE;
        loop {
            let last = &v["take_place"]["last"];
            if last["from"] == from && last["started"].as_u64().is_some_and(|t| t >= since) {
                return match some_text(&last["error"]) {
                    Some(e) => Err(late(&e)),
                    None if last["restart"] == true => Ok(()),
                    None => Err(late("the site's backup was stopped before it was in place")),
                };
            }
            if Instant::now() >= until {
                return Err(late("fetching the site's backup takes too long: try again"));
            }
            std::thread::sleep(EVERY);
            // (No place given: only how it does.)
            match self.list_copies(actor, &CopiesAt::default()) {
                Ok(now) => v = now,
                Err(e) => tracing::debug!("how the site's restore does: {}", e.message),
            }
        }
    }

    /// After a restore without a recovery file: the storage the site's copies are in, signed in to
    /// again with `remote`, and its backups' passphrase set again. (IDN seals both to the machine
    /// that was lost.) The other storages that need their sign-in again, by name.
    pub fn restore_sign_in(
        &self,
        remote: &StorageRemoteSet,
        passphrase: Option<&str>,
    ) -> Result<Vec<String>, ApiError> {
        let me = self.server_actor();
        let c = self.cloud_backup(&me)?;
        let id = &c.settings.location;
        let all = self.storage(&me)?.locations;
        if !all.iter().any(|l| l.id == *id) {
            return Err(self.site_not_in_place());
        }
        let change = StorageChange {
            remote: Some(remote.clone()),
            // (Typed another way, by address instead of name: the copies are there all the same.)
            moved: true,
            ..Default::default()
        };
        self.storage_put(&me, id, change)?;
        let set = &c.site_backups;
        if let Some(p) = passphrase
            && set.on
            && !set.passphrase_set
        {
            let want = SiteBackupsPut {
                on: true,
                every_hours: set.every_hours,
                keep: set.keep,
                passphrase: Some(p.to_string()),
            };
            self.put_site_backups(&me, want)?;
        }
        Ok(all
            .into_iter()
            .filter(|l| l.id != *id && l.remote.kind != StorageKind::Folder)
            .map(|l| l.name)
            .collect())
    }

    /// The lost machine's folder in the cloud copies is this one's from now on.
    pub fn restore_adopt(&self, from: &str) -> Result<(), ApiError> {
        let cmd = SiteCommand::RestoreAdoptMachine {
            old_folder: from.into(),
            machine: None,
        };
        self.restore_call(
            &self.server_actor(),
            "restoreAdopt",
            json!({"from": from}),
            &cmd,
        )
        .map(|_| ())
    }

    /// Takes the devices `lost` (a lost server's own: its Node, Codex, Cantor) out of the site:
    /// those that are offline and not this server's.
    pub fn restore_forget(&self, lost: &[String]) {
        let own = self.own_machines();
        for d in self.devices() {
            if !lost.contains(&d.fingerprint)
                || own.contains(&d.fingerprint)
                || d.health != DeviceHealth::Offline
            {
                continue;
            }
            match self.remove(&self.server_actor(), &d.fingerprint) {
                Ok(()) => tracing::info!("{} of the lost server is out of the site", d.name),
                Err(e) => tracing::warn!("{} of the lost server stays: {}", d.name, e.message),
            }
        }
    }

    /// The site's devices that are this server itself: its services and its IDN Node.
    pub fn own_machines(&self) -> Vec<String> {
        let mut all: BTreeSet<String> = lock(&self.own_services).clone();
        all.extend(lock(&self.own_node).clone());
        all.into_iter().collect()
    }

    /// This server's own IDN Node, by its fingerprint.
    pub fn note_own_node(&self, fingerprint: &str) {
        let mut own = lock(&self.own_node);
        if own.as_deref() != Some(fingerprint) {
            *own = Some(fingerprint.to_string());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copies_are_gathered_by_server() {
        let copies = json!([
            {"machine": "OLD (ab12cd)", "name": "OLD", "job": "library", "files": 13, "bytes": 900, "newest": 50},
            {"machine": "OLD (ab12cd)", "name": "OLD", "job": "settings-vesper", "files": 1, "bytes": 5, "newest": 70},
            {"machine": "NEWER (ef34ab)", "name": "NEWER", "job": "settings-vesper", "files": 1, "bytes": 5, "newest": 90},
            {"machine": "NEWER (ef34ab)", "name": "NEWER", "job": "site", "files": 1, "bytes": 5, "newest": 80},
            {"machine": "CAMERA (001122)", "name": "CAMERA", "job": "recordings-switcher", "files": 2, "bytes": 5, "newest": 99},
        ]);
        let s = servers_of(&copies);
        assert_eq!(s.len(), 2, "{s:?}");
        assert_eq!((s[0].name.as_str(), s[0].newest), ("NEWER", 90));
        assert!(s[0].backup && s[0].site && s[0].media_files == 0);
        assert_eq!(s[1].folder, "OLD (ab12cd)");
        assert!(s[1].backup && !s[1].site);
        assert_eq!((s[1].media_files, s[1].media_bytes), (13, 900));
        assert!(servers_of(&Value::Null).is_empty());
    }

    #[test]
    fn only_the_restore_asked_for_counts() {
        let status = json!({"site": {
            "running": {"job": "library", "started": 100, "items": {"here": 2, "of": 5, "owed_bytes": 70}},
            "last": {"job": "settings-vesper", "started": 90, "error": "", "done": {"left": []}},
        }});
        let r = restore_of(&status, "library", 100).unwrap();
        assert!(r.running && (r.items_here, r.items, r.bytes_owed) == (2, 5, 70));
        assert!(restore_of(&status, "library", 101).is_none());
        assert_eq!(
            restore_of(&status, BACKUP_JOB, 90).unwrap(),
            CopyRestore::default()
        );
        // One that ended before this one was asked for says nothing about it.
        assert!(restore_of(&status, BACKUP_JOB, 91).is_none());
        let stopped = json!({"site": {"running": null, "last": {"job": "library", "started": 5, "stopped": true, "error": ""}}});
        assert_eq!(
            restore_of(&stopped, "library", 1).unwrap().error,
            "it was stopped"
        );
    }

    #[test]
    fn a_site_set_aside_at_the_start_says_why() {
        let said = |r: &str| not_in_place(&json!({"at": 1, "reason": r, "kept": "x"}));
        assert!(said("machines_joined").contains("Another computer joined"));
        assert!(said("too_old").contains("more than a week"));
        assert!(said("failed").contains("couldn't be put in place"));
        assert!(not_in_place(&Value::Null).contains("can't come back. Restore it again"));
    }

    #[test]
    fn a_place_is_a_recovery_file_or_a_sign_in() {
        assert!(copies_at(&Default::default()).is_err());
        let file = CloudRestorePlace {
            recovery: Some("AAAA".into()),
            ..Default::default()
        };
        let e = copies_at(&file).unwrap_err();
        assert_eq!(e.field.as_deref(), Some("recoveryPassphrase"));
        let at = copies_at(&CloudRestorePlace {
            recovery_passphrase: Some("a passphrase".into()),
            location: Some(" Church drive ".into()),
            ..file
        })
        .unwrap();
        assert_eq!(at.name.as_deref(), Some("Church drive"));
        assert!(at.remote.is_none() && at.folder.is_none());
    }
}
