//! The site's PCs, the pairing codes with a role, and the set-up flag (README, "Site access
//! and pairing").
//!
//! - **One row per PC** (`site.json` `pcs`, at the site's server): its name, its role, and the
//!   ids of its app keys: its Vesper Launcher's machine key ([`crate::launchers`]; the row's id
//!   is then the Launcher's machine id) and one key per app ([`protocol::PcApp`]: Oriel,
//!   Transept; each shared by everyone using that app on the PC). A PC paired by Oriel alone gets an id of its own (`pc-` and 16 hex digits).
//!   Remove revokes every key of the row. A key revoked elsewhere (Vesper Site Manager ▸ Security, the
//!   unused-key sweep) leaves its row, and a row left without keys goes
//!   ([`Site::prune_pcs`]); a row that goes either way has its link machine revoked. At the site's server a named key for `app:vesper` counts only
//!   while it is a PC's ([`Site::verify`]).
//! - **Minted codes**: one-time codes an admin makes with a role, kept in memory (a restart
//!   ends them), at most [`protocol::MAX_MINTED_PAIRING_CODES`] at once, each for
//!   [`SiteConfig::minted_code_life`]; checked before the rolling code
//!   ([`crate::auth::Auth::check_code`]).
//! - **Set up**: a new site isn't set up; the first PC paired since holds the setup until it
//!   is finished (`POST /api/v1/site/setup`) or taken over. Until then the rolling code gives
//!   admin ([`Site::rolling_role`]).

use super::*;
use protocol::{
    AppKeyState, FinishSetup, PairedKey, PairingCodeKind, PcApp, PcKey, PutPc, SetupHolder,
    SitePairingCode, SitePc, SitePcApp, SiteSetupState,
};

/// Who holds the setup of a site not set up yet.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Holder {
    /// A PC (its id).
    Pc(String),
    /// The server machine itself.
    ServerMachine,
}

/// A PC row in `site.json`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Pc {
    /// Its name.
    pub(crate) name: String,
    /// Its role.
    pub(crate) role: PcRole,
    /// Its Launcher's machine key (id).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) launcher_key: Option<String>,
    /// Its app keys (ids), one per app at most.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) app_keys: BTreeMap<PcApp, String>,
    /// Oriel in a web browser.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) browser: bool,
    /// Paired through this relay.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) via: Option<String>,
    /// When it first paired (Unix seconds).
    pub(crate) paired_at: u64,
}

impl Pc {
    fn keys(&self) -> impl Iterator<Item = &String> {
        self.launcher_key.iter().chain(self.app_keys.values())
    }
}

/// The names pairing gives PC `pc`'s keys for its name now, by key id: its Launcher's
/// (`Vesper Launcher – <name>`) and each app's (`Oriel – <name>`, …).
fn pc_key_names(pc: &Pc) -> Vec<(String, String)> {
    // The address only names a PC without a name, which a row never is.
    let ip = IpAddr::from([0, 0, 0, 0]);
    pc.launcher_key
        .iter()
        .map(|k| (k.clone(), launchers::launcher_key_name(&pc.name, ip)))
        .chain(
            pc.app_keys
                .iter()
                .map(|(app, k)| (k.clone(), crate::auth::app_key_name(*app, &pc.name, ip))),
        )
        .collect()
}

/// A minted pairing code waiting.
#[derive(Clone, Debug)]
pub(crate) struct Minted {
    code: String,
    role: PcRole,
    made_by: String,
    until: Instant,
}

/// The longest PC name.
pub const PC_NAME_MAX: usize = 40;

/// A PC's name from what a client typed: trimmed, control characters out, at most
/// [`PC_NAME_MAX`] characters; empty: `client at <ip>` (`machine at <ip>` for a Launcher).
pub fn pc_name(typed: &str, ip: IpAddr, launcher: bool) -> String {
    let n: String = typed
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(PC_NAME_MAX)
        .collect();
    match n.trim_end() {
        "" if launcher => format!("machine at {ip}"),
        "" => format!("client at {ip}"),
        n => n.to_string(),
    }
}

/// A new id for a PC paired without a Launcher: `pc-` and 16 hex digits.
fn new_pc_id() -> String {
    let mut b = [0u8; 8];
    getrandom::fill(&mut b).expect("the operating system's random source failed");
    format!(
        "pc-{}",
        b.iter().map(|x| format!("{x:02x}")).collect::<String>()
    )
}

/// A random 6-digit code.
fn six_digits() -> String {
    const LIMIT: u32 = u32::MAX - u32::MAX % 1_000_000;
    loop {
        let mut b = [0u8; 4];
        getrandom::fill(&mut b).expect("the operating system's random source failed");
        let n = u32::from_le_bytes(b);
        if n < LIMIT {
            return format!("{:06}", n % 1_000_000);
        }
    }
}

/// The row ids whose keys are in `ids`, and every key of those rows not in `live`: what
/// [`Site::prune_pcs`] takes off. Rows bound after `bound` was taken are left alone.
fn prune(pcs: &mut BTreeMap<String, Pc>, bound: &BTreeSet<String>, live: &BTreeSet<&str>) -> bool {
    let gone = |k: &Option<String>| {
        k.as_ref()
            .is_some_and(|k| bound.contains(k) && !live.contains(k.as_str()))
    };
    let mut changed = false;
    for pc in pcs.values_mut() {
        if gone(&pc.launcher_key) {
            pc.launcher_key = None;
            changed = true;
        }
        let before = pc.app_keys.len();
        pc.app_keys
            .retain(|_, k| !(bound.contains(k) && !live.contains(k.as_str())));
        changed |= pc.app_keys.len() != before;
    }
    let before = pcs.len();
    pcs.retain(|_, pc| pc.keys().next().is_some());
    changed || pcs.len() != before
}

impl Site {
    /// The role the rolling code gives: admin until the site is set up, operator after.
    pub fn rolling_role(&self) -> PcRole {
        if lock(&self.state).stored.set_up {
            PcRole::Operator
        } else {
            PcRole::Admin
        }
    }

    /// The PC whose key `key_id` is: its id and row.
    pub(crate) fn pc_of_key(&self, key_id: &str) -> Option<(String, Pc)> {
        pc_of(&lock(&self.state).stored, key_id)
    }

    /// PC `id`'s name.
    pub fn pc_name(&self, id: &str) -> Option<String> {
        lock(&self.state).stored.pcs.get(id).map(|p| p.name.clone())
    }

    /// The id of the PC a key is (`SiteApiKey.pc`).
    pub(crate) fn pc_id_of_key(&self, key_id: &str) -> Option<String> {
        self.pc_of_key(key_id).map(|(id, _)| id)
    }

    /// Records a PC paired just now with its keys, made at this server: `id` its Launcher's
    /// machine id (a new `pc-…` id without one). A machine pairing again keeps its row: its
    /// keys and its link machine from before are revoked, and it takes the new name and role. While the site isn't
    /// set up and nobody holds the setup, this PC holds it. The row's id.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn add_pc(
        &self,
        id: Option<&str>,
        name: &str,
        role: PcRole,
        launcher_key: Option<&str>,
        app_keys: &BTreeMap<PcApp, String>,
        browser: bool,
        via: Option<&str>,
    ) -> String {
        let id = id.map(str::to_string).unwrap_or_else(new_pc_id);
        let (again, old): (bool, Vec<String>) = {
            let mut st = lock(&self.state);
            let before = st.stored.pcs.get(&id).cloned();
            let paired_at = before.as_ref().map_or_else(unix_now, |p| p.paired_at);
            st.stored.pcs.insert(
                id.clone(),
                Pc {
                    name: name.to_string(),
                    role,
                    launcher_key: launcher_key.map(str::to_string),
                    app_keys: app_keys.clone(),
                    browser,
                    via: via.map(str::to_string),
                    paired_at,
                },
            );
            if !st.stored.set_up && st.stored.setup_holder.is_none() {
                st.stored.setup_holder = Some(Holder::Pc(id.clone()));
                tracing::info!(pc = %name, "the site isn't set up yet: this PC holds its setup");
            }
            self.save(&st);
            let again = before.is_some();
            let old = before
                .map(|b| {
                    b.keys()
                        .filter(|k| {
                            Some(k.as_str()) != launcher_key && !app_keys.values().any(|a| a == *k)
                        })
                        .cloned()
                        .collect()
                })
                .unwrap_or_default();
            (again, old)
        };
        if !old.is_empty() {
            self.end_sessions_of(&id);
        }
        if again {
            // Its link machine from before goes too: the pairing's new enrolment token makes
            // the PC a new one (the old one would stay a member with this row's tag).
            self.revoke_pc_link(&id);
        }
        for k in old {
            match self.revoke_key_as_server(&k) {
                Ok(()) => {
                    tracing::info!(key = %k, pc = %id, "the PC paired again: its key from before is revoked")
                }
                Err(e) => {
                    tracing::warn!(key = %k, pc = %id, "revoking the PC's key from before: {}", e.message)
                }
            }
        }
        self.changed([SitePart::Pcs, SitePart::ApiKeys, SitePart::Status]);
        id
    }

    /// `GET /api/v1/site/pcs`: the PCs, by name.
    pub fn pcs(&self, actor: &Actor) -> Vec<SitePc> {
        let keys: HashMap<String, host::ApiKeyInfo> = self
            .handle()
            .map(|h| {
                h.api_keys()
                    .into_iter()
                    .map(|k| (k.id.clone(), k))
                    .collect()
            })
            .unwrap_or_default();
        let key = |id: &Option<String>| {
            id.as_ref().map(|id| match keys.get(id) {
                Some(k) => PcKey {
                    key_id: id.clone(),
                    created_at: rfc3339(k.created),
                    last_used: k.last_used.map(rfc3339),
                },
                None => PcKey {
                    key_id: id.clone(),
                    created_at: String::new(),
                    last_used: None,
                },
            })
        };
        let st = lock(&self.state);
        let holder = match &st.stored.setup_holder {
            Some(Holder::Pc(id)) if !st.stored.set_up => Some(id.clone()),
            _ => None,
        };
        let _ = actor;
        let mut out: Vec<SitePc> = st
            .stored
            .pcs
            .iter()
            .map(|(id, pc)| {
                let launcher = key(&pc.launcher_key);
                let apps: Vec<SitePcApp> = pc
                    .app_keys
                    .iter()
                    .filter_map(|(app, id)| {
                        let k = key(&Some(id.clone()))?;
                        let state = if k.last_used.is_none() && launcher.is_some() {
                            AppKeyState::NotInstalled
                        } else {
                            AppKeyState::InUse
                        };
                        Some(SitePcApp {
                            app: *app,
                            key: k,
                            state,
                        })
                    })
                    .collect();
                let last_seen = launcher
                    .iter()
                    .chain(apps.iter().map(|a| &a.key))
                    .filter_map(|k| k.last_used.clone())
                    .max();
                SitePc {
                    id: id.clone(),
                    name: pc.name.clone(),
                    role: pc.role,
                    launcher,
                    apps,
                    browser: pc.browser,
                    via: pc.via.clone(),
                    paired_at: rfc3339(pc.paired_at),
                    last_seen,
                    setup_holder: holder.as_deref() == Some(id.as_str()),
                    keys_not_renamed: Vec::new(),
                }
            })
            .collect();
        drop(st);
        out.sort_by(|a, b| (a.name.to_lowercase(), &a.id).cmp(&(b.name.to_lowercase(), &b.id)));
        out
    }

    /// One PC as listed.
    fn listed_pc(&self, actor: &Actor, id: &str) -> Result<SitePc, ApiError> {
        self.pcs(actor)
            .into_iter()
            .find(|p| p.id == id)
            .ok_or_else(|| no_pc(id))
    }

    /// `PUT /api/v1/site/pcs/{id}` (admins): a new name or role. A new name renames its keys
    /// too, as pairing names them ([`pc_key_names`]; IDN's `api_key_rename`, the keys go on
    /// working); a key that couldn't be renamed keeps its old name, never holds up the PC's
    /// rename, and is said in the answer (`keysNotRenamed`) and the audit.
    pub fn put_pc(&self, actor: &Actor, id: &str, want: PutPc) -> Result<SitePc, ApiError> {
        let mut detail = json!({"pc": id, "name": want.name, "role": want.role});
        let r = (|| {
            self.require(actor, Role::Admin)?;
            let name = match &want.name {
                Some(n) => {
                    let n = n.trim();
                    if n.is_empty()
                        || n.chars().count() > PC_NAME_MAX
                        || n.chars().any(char::is_control)
                    {
                        return Err(api_err(
                            ErrorCode::BadRequest,
                            format!(
                                "a PC's name is 1 to {PC_NAME_MAX} characters, without control characters"
                            ),
                        ));
                    }
                    Some(n.to_string())
                }
                None => None,
            };
            let mut st = lock(&self.state);
            let pc = st.stored.pcs.get_mut(id).ok_or_else(|| no_pc(id))?;
            let new_name = name.as_ref().is_some_and(|n| *n != pc.name);
            // A PC with a Launcher is a machine of the site: its Node takes the new name.
            let renamed = new_name && pc.launcher_key.is_some();
            if let Some(n) = name {
                pc.name = n;
            }
            if let Some(r) = want.role {
                pc.role = r;
            }
            let keys = if new_name {
                pc_key_names(pc)
            } else {
                Vec::new()
            };
            self.save(&st);
            Ok((renamed, keys))
        })();
        let not_renamed = match &r {
            Ok((_, keys)) => self.rename_keys(actor, keys),
            Err(_) => Vec::new(),
        };
        if !not_renamed.is_empty() {
            detail["keysNotRenamed"] = json!(not_renamed);
        }
        self.audit(
            actor,
            "pc/update",
            &detail,
            r.as_ref().err().map(|e| e.message.as_str()),
        );
        let (renamed, keys) = r?;
        if renamed {
            // Its machine's IDN Node named after the row ([`crate::machine_names`]).
            self.owe_pc_name(id);
        }
        self.changed([SitePart::Pcs, SitePart::Session]);
        if !keys.is_empty() {
            self.changed([SitePart::ApiKeys]);
        }
        let mut out = self.listed_pc(actor, id)?;
        out.keys_not_renamed = not_renamed;
        Ok(out)
    }

    /// Renames a PC's keys in the Site Manager (`(id, name)`, as [`pc_key_names`] makes them),
    /// as `actor`. Each that couldn't be: `"<key id>: <why>"` (the key keeps its old name and
    /// goes on working).
    fn rename_keys(&self, actor: &Actor, keys: &[(String, String)]) -> Vec<String> {
        keys.iter()
            .filter_map(|(id, name)| {
                let cmd = SiteCommand::ApiKeyRename {
                    id: id.clone(),
                    name: name.clone(),
                };
                let e = self.run(actor, &cmd).err()?;
                tracing::warn!(key = %id, "the PC's key keeps its old name: {}", e.message);
                Some(format!("{id}: {}", e.message))
            })
            .collect()
    }

    /// `DELETE /api/v1/site/pcs/{id}` (admins): Remove. Every key of the row is revoked, its
    /// sessions end, and the setup is released if it held it.
    pub fn remove_pc(&self, actor: &Actor, id: &str) -> Result<(), ApiError> {
        let r = self
            .require(actor, Role::Admin)
            .and_then(|_| self.drop_pc(actor, id));
        self.audit(
            actor,
            "pc/remove",
            &json!({"pc": id}),
            r.as_ref().err().map(|e| e.message.as_str()),
        );
        r
    }

    /// `DELETE /api/v1/site/pcs/me`: the calling PC's own row, when it has no Launcher key
    /// (Oriel dropping the row it paired by itself, once it has the PC's key from its
    /// Launcher).
    pub fn remove_own_pc(&self, actor: &Actor) -> Result<(), ApiError> {
        let r = (|| {
            let Some(pc) = &actor.pc else {
                return Err(api_err(
                    ErrorCode::BadRequest,
                    "this request comes from no PC of the site",
                ));
            };
            let has_launcher = lock(&self.state)
                .stored
                .pcs
                .get(&pc.id)
                .is_some_and(|p| p.launcher_key.is_some());
            if has_launcher {
                return Err(api_err(
                    ErrorCode::Conflict,
                    "this PC's row has its Launcher's key: an admin removes it",
                ));
            }
            self.drop_pc(actor, &pc.id)
        })();
        self.audit(
            actor,
            "pc/remove_own",
            &json!({"pc": actor.pc.as_ref().map(|p| p.id.clone())}),
            r.as_ref().err().map(|e| e.message.as_str()),
        );
        r
    }

    /// `DELETE /api/v1/updates/launchers/{machineId}` (that machine's Launcher key): the
    /// machine leaves the site (`vesper-launcher leave`): its PC row goes as an admin's Remove
    /// takes it (every key revoked, the Launcher key that asked too), as the site's
    /// administrator for the Launcher (`client`, `peer`) in the audit. Only on the site's
    /// server (`409` naming it elsewhere).
    pub fn launcher_leave(
        &self,
        key: &launchers::LauncherKey,
        client: &str,
        peer: IpAddr,
    ) -> Result<(), ApiError> {
        let mut actor = self.server_actor();
        actor.client = client.to_string();
        actor.peer = peer.to_string();
        // Only the site's server keeps its PCs: a server in another server's site (or one
        // whose Site Manager is off) can't take the row away, so it says where to leave. The
        // Launcher reads the host back to leave there (`protocol::leave_elsewhere_host`).
        let r = match self.handle() {
            Some(_) => self.drop_pc(&actor, &key.machine_id),
            None => Err(api_err(
                ErrorCode::Conflict,
                match self.member() {
                    Some(m) => protocol::leave_elsewhere_message(&m.server),
                    None => "this server runs no site now: an admin removes this PC in Vesper Site Manager ▸ \
                             PCs on the site's server"
                        .to_string(),
                },
            )),
        };
        self.audit(
            &actor,
            "pc/leave",
            &json!({"pc": key.machine_id}),
            r.as_ref().err().map(|e| e.message.as_str()),
        );
        r
    }

    /// Takes a PC's row away: its keys revoked (as `actor`, through the Site Manager's admin),
    /// its sessions ended, the setup released.
    fn drop_pc(&self, actor: &Actor, id: &str) -> Result<(), ApiError> {
        let pc = {
            let mut st = lock(&self.state);
            let pc = st.stored.pcs.remove(id).ok_or_else(|| no_pc(id))?;
            if st.stored.setup_holder == Some(Holder::Pc(id.to_string())) {
                st.stored.setup_holder = None;
            }
            self.save(&st);
            pc
        };
        self.end_sessions_of(id);
        let mut failed = Vec::new();
        for k in pc.keys() {
            if let Err(e) = self.revoke_key_as_server(k) {
                // Gone or revoked already is fine.
                if e.code != ErrorCode::NotFound {
                    tracing::warn!(key = %k, pc = %id, "revoking a removed PC's key: {}", e.message);
                    failed.push(e.message);
                }
            }
        }
        // Its machine on the link (enrolled at its Launcher's pairing) goes with it.
        self.revoke_pc_link(id);
        self.forget_alerts_of(id);
        tracing::info!(pc = %pc.name, id, by = %actor.client, "PC removed: its keys are revoked");
        self.changed([
            SitePart::Pcs,
            SitePart::ApiKeys,
            SitePart::Status,
            SitePart::Session,
        ]);
        match failed.is_empty() {
            true => Ok(()),
            false => Err(api_err(
                ErrorCode::Unavailable,
                format!(
                    "the PC is removed, but not every key could be revoked: {}",
                    failed.join("; ")
                ),
            )),
        }
    }

    /// The keys of PC rows that are gone or revoked in the site come off their rows; a row
    /// left without keys goes (and releases the setup). `bound`: the keys of the rows, taken
    /// before `keys` were listed (a row bound since keeps its keys). Whether anything changed.
    pub(crate) fn prune_pcs(&self, bound: &BTreeSet<String>, keys: &[host::ApiKeyInfo]) -> bool {
        let live: BTreeSet<&str> = keys
            .iter()
            .filter(|k| !k.revoked)
            .map(|k| k.id.as_str())
            .collect();
        let gone: Vec<String> = {
            let mut st = lock(&self.state);
            let before: BTreeSet<String> = st.stored.pcs.keys().cloned().collect();
            if !prune(&mut st.stored.pcs, bound, &live) {
                return false;
            }
            let gone: Vec<String> = before
                .into_iter()
                .filter(|id| !st.stored.pcs.contains_key(id))
                .collect();
            if let Some(Holder::Pc(h)) = &st.stored.setup_holder
                && gone.contains(h)
            {
                st.stored.setup_holder = None;
            }
            self.save(&st);
            gone
        };
        for id in &gone {
            self.end_sessions_of(id);
            // A row that went (its keys gone or revoked) takes its link machine with it, as
            // a removed one does.
            self.revoke_pc_link(id);
        }
        self.changed([SitePart::Pcs, SitePart::Status]);
        true
    }

    /// The key ids of the PC rows now (for [`Site::prune_pcs`]).
    pub(crate) fn pc_keys(&self) -> BTreeSet<String> {
        lock(&self.state)
            .stored
            .pcs
            .values()
            .flat_map(|p| p.keys().cloned())
            .collect()
    }

    /// Takes the keys `ids` off their rows at once (revoked here), rows left without keys go.
    pub(crate) fn forget_keys(&self, ids: &[&str]) {
        let bound: BTreeSet<String> = ids.iter().map(|s| s.to_string()).collect();
        self.prune_pcs(&bound, &[]);
    }

    /// `POST /api/v1/updates/launchers/{machineId}/app-key/{app}` (that machine's Launcher
    /// key): the PC's key for `app`, made or re-issued (the one before is revoked). Made as the
    /// site's administrator for the Launcher (`client`, `peer`) in the Site Manager's audit.
    pub fn reissue_app_key(
        &self,
        key: &launchers::LauncherKey,
        app: PcApp,
        client: &str,
        peer: IpAddr,
    ) -> Result<PairedKey, ApiError> {
        let mut actor = self.server_actor();
        actor.client = client.to_string();
        actor.peer = peer.to_string();
        let r = (|| {
            let pc = lock(&self.state)
                .stored
                .pcs
                .get(&key.machine_id)
                .cloned()
                .ok_or_else(|| no_pc(&key.machine_id))?;
            let (token, id) = self.make_key(
                idn_users::ADMIN,
                &actor.caller(),
                &crate::auth::app_key_name(app, &pc.name, peer),
                app_audience(),
                None,
            )?;
            let old = {
                let mut st = lock(&self.state);
                match st.stored.pcs.get_mut(&key.machine_id) {
                    Some(p) => {
                        let old = p.app_keys.insert(app, id.clone());
                        self.save(&st);
                        old
                    }
                    None => {
                        drop(st);
                        let _ = self.revoke_key_as_server(&id);
                        return Err(no_pc(&key.machine_id));
                    }
                }
            };
            if let Some(old) = old
                && let Err(e) = self.revoke_key_as_server(&old)
            {
                tracing::warn!(key = %old, %app, "revoking the PC's app key from before: {}", e.message);
            }
            Ok(PairedKey { token, key_id: id })
        })();
        self.audit(
            &actor,
            "pc/app_key",
            &json!({"pc": key.machine_id, "app": app, "key": r.as_ref().ok().map(|k| k.key_id.clone())}),
            r.as_ref().err().map(|e| e.message.as_str()),
        );
        self.changed([SitePart::Pcs, SitePart::ApiKeys]);
        r
    }

    // ---- minted codes -----------------------------------------------------------------------

    /// `POST /api/v1/site/pairing-codes` (admins): a one-time code with `role`.
    pub fn mint_code(&self, actor: &Actor, role: PcRole) -> Result<SitePairingCode, ApiError> {
        let r = (|| {
            self.require(actor, Role::Admin)?;
            self.running()?;
            self.expire_minted();
            let mut st = lock(&self.state);
            if st.minted.len() >= protocol::MAX_MINTED_PAIRING_CODES {
                return Err(api_err(
                    ErrorCode::Conflict,
                    format!(
                        "{} pairing codes are waiting already: take one back first",
                        protocol::MAX_MINTED_PAIRING_CODES
                    ),
                ));
            }
            let code = loop {
                let c = six_digits();
                if !st.minted.values().any(|m| m.code == c) {
                    break c;
                }
            };
            st.minted_next += 1;
            let id = st.minted_next;
            let made_by = match &actor.pc {
                Some(pc) => format!(
                    "{} ({})",
                    actor
                        .user
                        .clone()
                        .unwrap_or_else(|| idn_users::ADMIN.into()),
                    pc.name
                ),
                None => actor.client.clone(),
            };
            let m = Minted {
                code,
                role,
                made_by,
                until: Instant::now() + self.cfg.minted_code_life,
            };
            let shown = minted_code(id, &m);
            st.minted.insert(id, m);
            Ok(shown)
        })();
        self.audit(
            actor,
            "pairing_code/mint",
            &json!({"role": role, "id": r.as_ref().ok().and_then(|c| c.id)}),
            r.as_ref().err().map(|e| e.message.as_str()),
        );
        if r.is_ok() {
            self.changed([SitePart::PairingCodes]);
        }
        r
    }

    /// `GET /api/v1/site/pairing-codes`: the minted codes waiting.
    pub fn minted_codes(&self) -> Vec<SitePairingCode> {
        self.expire_minted();
        lock(&self.state)
            .minted
            .iter()
            .map(|(id, m)| minted_code(*id, m))
            .collect()
    }

    /// `DELETE /api/v1/site/pairing-codes/{id}` (admins).
    pub fn cancel_minted(&self, actor: &Actor, id: u64) -> Result<(), ApiError> {
        let r = self.require(actor, Role::Admin).and_then(|_| {
            self.expire_minted();
            lock(&self.state)
                .minted
                .remove(&id)
                .map(|_| ())
                .ok_or_else(|| {
                    api_err(
                        ErrorCode::NotFound,
                        format!("no pairing code {id} is waiting"),
                    )
                })
        });
        self.audit(
            actor,
            "pairing_code/cancel",
            &json!({"id": id}),
            r.as_ref().err().map(|e| e.message.as_str()),
        );
        if r.is_ok() {
            self.changed([SitePart::PairingCodes]);
        }
        r
    }

    /// A minted code typed in a pairing: used up when it is one (its role).
    pub fn take_minted_code(&self, code: &str) -> Option<PcRole> {
        self.expire_minted();
        let mut st = lock(&self.state);
        let id = st
            .minted
            .iter()
            .find(|(_, m)| crate::auth::same(code, &m.code))
            .map(|(id, _)| *id)?;
        let m = st.minted.remove(&id)?;
        drop(st);
        self.changed([SitePart::PairingCodes]);
        Some(m.role)
    }

    /// Minted codes past their life go.
    pub(crate) fn expire_minted(&self) {
        let ended = {
            let mut st = lock(&self.state);
            let n = st.minted.len();
            let now = Instant::now();
            st.minted.retain(|_, m| m.until > now);
            n != st.minted.len()
        };
        if ended {
            self.changed([SitePart::PairingCodes]);
        }
    }

    // ---- the setup ----------------------------------------------------------------------------

    /// `SiteStatus.setup`.
    pub(crate) fn setup_state(&self, actor: &Actor) -> SiteSetupState {
        let st = lock(&self.state);
        let holder = (!st.stored.set_up)
            .then(|| st.stored.setup_holder.clone())
            .flatten()
            .map(|h| match h {
                Holder::Pc(id) => SetupHolder {
                    name: st
                        .stored
                        .pcs
                        .get(&id)
                        .map(|p| p.name.clone())
                        .unwrap_or_default(),
                    pc_id: Some(id),
                },
                Holder::ServerMachine => SetupHolder {
                    pc_id: None,
                    name: SERVER_MACHINE.to_string(),
                },
            });
        let you_hold = !st.stored.set_up
            && (actor.local
                || matches!((&st.stored.setup_holder, &actor.pc), (Some(Holder::Pc(h)), Some(pc)) if *h == pc.id));
        SiteSetupState {
            set_up: st.stored.set_up,
            holder,
            you_hold,
        }
    }

    /// While the site isn't set up, only its holder (or the server machine) changes the access
    /// and the admin password (`409` names the holder).
    pub(crate) fn may_set_up(&self, actor: &Actor) -> Result<(), ApiError> {
        if actor.local {
            return Ok(());
        }
        let st = lock(&self.state);
        if st.stored.set_up {
            return Ok(());
        }
        match (&st.stored.setup_holder, &actor.pc) {
            (Some(Holder::Pc(h)), Some(pc)) if *h == pc.id => Ok(()),
            (None, Some(_)) => Ok(()),
            (Some(Holder::Pc(h)), _) => Err(api_err(
                ErrorCode::Conflict,
                format!(
                    "the site is being set up from {}: finish it there, or take the setup over",
                    st.stored.pcs.get(h).map_or(h.as_str(), |p| p.name.as_str())
                ),
            )),
            (Some(Holder::ServerMachine), _) => Err(api_err(
                ErrorCode::Conflict,
                "the site is being set up from the server machine: finish it there, or take the setup over",
            )),
            (None, None) => Err(api_err(
                ErrorCode::Conflict,
                "the site is set up from one of its PCs or from the server machine",
            )),
        }
    }

    /// `POST /api/v1/site/setup`: the access setup and the admin password, and the site is set
    /// up (its holder with the role admin, or the server machine).
    pub fn finish_setup(&self, actor: &Actor, want: FinishSetup) -> Result<(), ApiError> {
        let detail =
            json!({"access": want.access.as_str(), "adminPassword": want.admin_password.is_some()});
        let r = (|| {
            if lock(&self.state).stored.set_up {
                return Err(api_err(ErrorCode::Conflict, "the site is set up already"));
            }
            self.may_set_up(actor)?;
            self.require(actor, Role::Admin)?;
            if let Some(p) = &want.admin_password {
                valid_admin_password(p)?;
            }
            let has_password = lock(&self.state).stored.admin_password_hash.is_some();
            if want.access == AccessSetup::OperatorPcs
                && want.admin_password.is_none()
                && !has_password
            {
                return Err(api_err(
                    ErrorCode::BadRequest,
                    "operator PCs need the admin password (adminPassword)",
                ));
            }
            if want.access == AccessSetup::Users {
                needs_admin_user(
                    &self.users(),
                    "full users need an admin user: add a user with the role admin first",
                )?;
            }
            let hash = want
                .admin_password
                .as_deref()
                .map(hash_secret)
                .transpose()?;
            let mut st = lock(&self.state);
            if let Some(h) = hash {
                st.stored.admin_password_hash = Some(h);
            }
            st.stored.access = want.access;
            st.stored.set_up = true;
            st.stored.setup_holder = None;
            st.stored.damaged = false;
            st.sessions.clear();
            self.save(&st);
            Ok(())
        })();
        self.audit(
            actor,
            "setup/done",
            &detail,
            r.as_ref().err().map(|e| e.message.as_str()),
        );
        if r.is_ok() {
            tracing::info!(access = want.access.as_str(), "the site is set up");
            self.changed([
                SitePart::Status,
                SitePart::Session,
                SitePart::Pcs,
                SitePart::PairingCodes,
            ]);
        }
        r
    }

    /// `POST /api/v1/site/setup/take-over`: the caller's PC (or the server machine) holds the
    /// setup now (admins).
    pub fn take_over_setup(&self, actor: &Actor) -> Result<(), ApiError> {
        let r = (|| {
            self.require(actor, Role::Admin)?;
            let holder = match (&actor.pc, actor.local) {
                (_, true) => Holder::ServerMachine,
                (Some(pc), false) => Holder::Pc(pc.id.clone()),
                (None, false) => {
                    return Err(api_err(
                        ErrorCode::BadRequest,
                        "the setup is held by a PC of the site or the server machine",
                    ));
                }
            };
            let mut st = lock(&self.state);
            if st.stored.set_up {
                return Err(api_err(ErrorCode::Conflict, "the site is set up already"));
            }
            st.stored.setup_holder = Some(holder);
            self.save(&st);
            Ok(())
        })();
        self.audit(
            actor,
            "setup/take_over",
            &json!({}),
            r.as_ref().err().map(|e| e.message.as_str()),
        );
        if r.is_ok() {
            self.changed([SitePart::Status, SitePart::Pcs]);
        }
        r
    }
}

/// The PC whose key `key_id` is, in `stored`.
pub(crate) fn pc_of(stored: &Stored, key_id: &str) -> Option<(String, Pc)> {
    stored
        .pcs
        .iter()
        .find(|(_, p)| p.keys().any(|k| k == key_id))
        .map(|(id, p)| (id.clone(), p.clone()))
}

fn minted_code(id: u64, m: &Minted) -> SitePairingCode {
    SitePairingCode {
        code: m.code.clone(),
        role: m.role,
        kind: PairingCodeKind::Minted,
        expires_in_seconds: m
            .until
            .saturating_duration_since(Instant::now())
            .as_secs_f64()
            .ceil() as u64,
        id: Some(id),
        made_by: Some(m.made_by.clone()),
    }
}

fn no_pc(id: &str) -> ApiError {
    api_err(ErrorCode::NotFound, format!("no PC {id} in the site"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(l: Option<&str>, o: Option<&str>) -> Pc {
        Pc {
            name: "Booth".into(),
            role: PcRole::Operator,
            launcher_key: l.map(str::to_string),
            app_keys: o
                .map(|o| (PcApp::Oriel, o.to_string()))
                .into_iter()
                .collect(),
            browser: false,
            via: None,
            paired_at: 0,
        }
    }

    /// Keys gone or revoked come off their rows, a row without keys goes; a row bound after
    /// the keys were listed (not in `bound`) keeps its keys.
    #[test]
    fn pruning_takes_off_dead_keys_and_empty_rows() {
        let mut pcs: BTreeMap<String, Pc> = [
            ("m-1", row(Some("l1"), Some("o1"))),
            ("pc-a", row(None, Some("o2"))),
            ("m-3", row(Some("l3"), None)),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v))
        .collect();
        // m-1's Transept key lives on while its Oriel key went.
        pcs.get_mut("m-1")
            .unwrap()
            .app_keys
            .insert(PcApp::Transept, "t1".into());
        let bound: BTreeSet<String> = ["l1", "o1", "t1", "o2", "l3"].map(String::from).into();
        // Bound meanwhile: not in the list.
        pcs.insert("m-4".into(), row(Some("l4"), Some("o4")));
        let live: BTreeSet<&str> = ["l1", "t1", "l3"].into();
        assert!(prune(&mut pcs, &bound, &live));
        let mut m1 = row(Some("l1"), None);
        m1.app_keys.insert(PcApp::Transept, "t1".into());
        assert_eq!(pcs["m-1"], m1);
        assert!(!pcs.contains_key("pc-a"), "no key left");
        assert_eq!(pcs["m-3"], row(Some("l3"), None));
        assert_eq!(pcs["m-4"], row(Some("l4"), Some("o4")));
        assert!(!prune(&mut pcs, &bound, &live));
    }

    #[test]
    fn names_and_ids() {
        let ip: IpAddr = "192.0.2.7".parse().unwrap();
        assert_eq!(pc_name(" Booth\u{7} laptop ", ip, false), "Booth laptop");
        assert_eq!(pc_name("", ip, false), "client at 192.0.2.7");
        assert_eq!(pc_name(" ", ip, true), "machine at 192.0.2.7");
        assert_eq!(
            pc_name(&"x".repeat(99), ip, false).chars().count(),
            PC_NAME_MAX
        );
        let id = new_pc_id();
        assert!(id.starts_with("pc-") && id.len() == 19, "{id}");
        assert!(
            launchers::valid_machine_id(&id),
            "a PC id is a valid path segment"
        );
        assert_eq!(six_digits().len(), 6);
    }

    /// The site's state, without a Site Manager.
    fn site() -> (Arc<Site>, PathBuf) {
        let data = std::env::temp_dir().join(format!("vesper-pcs-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&data).unwrap();
        let (tx, _) = broadcast::channel(16);
        (
            Site::load(&data, "Booth", SiteConfig::off(), tx).unwrap(),
            data,
        )
    }

    fn oriel(key: &str) -> BTreeMap<PcApp, String> {
        [(PcApp::Oriel, key.to_string())].into()
    }

    fn pc_access(key: &str, session: Option<&str>) -> Access {
        Access::Paired(crate::auth::Client {
            id: key.into(),
            name: format!("Oriel – {key}"),
            session: session.map(str::to_string),
        })
    }

    /// The effective role for each access setup: the PC's role, an unlocked session, a
    /// signed-in session (the user's own role), and the server machine always admin. A
    /// sign-in never lowers a session.
    #[test]
    fn the_effective_role_for_each_setup() {
        let (site, data) = site();
        let ip: IpAddr = [192, 0, 2, 7].into();
        let op = site.add_pc(
            None,
            "Operator PC",
            PcRole::Operator,
            None,
            &oriel("k-op"),
            false,
            None,
        );
        let adm = site.add_pc(
            None,
            "Admin PC",
            PcRole::Admin,
            None,
            &oriel("k-adm"),
            false,
            None,
        );
        let role = |key: &str, session: Option<&str>| site.actor(&pc_access(key, session), ip).role;
        // The first PC paired holds the setup.
        assert_eq!(
            site.setup_state(&site.actor(&pc_access("k-op", None), ip))
                .holder
                .unwrap()
                .pc_id,
            Some(op.clone())
        );
        assert_eq!(
            site.rolling_role(),
            PcRole::Admin,
            "not set up: the rolling code gives admin"
        );
        // Open: every PC is admin.
        assert_eq!(role("k-op", None), Some(Role::Admin));
        assert_eq!(
            role("unknown-key", None),
            Some(Role::Admin),
            "a key without a PC here"
        );
        // Operator PCs: the PC's role; an unlocked session is admin, others aren't.
        {
            let mut st = lock(&site.state);
            st.stored.access = AccessSetup::OperatorPcs;
            st.stored.set_up = true;
        }
        assert_eq!(site.rolling_role(), PcRole::Operator);
        assert_eq!(role("k-op", None), Some(Role::Operator));
        assert_eq!(role("k-adm", None), Some(Role::Admin));
        assert_eq!(role("unknown-key", None), Some(Role::Operator));
        site.open_session(&op, None);
        let s = lock(&site.state).sessions.keys().next().cloned().unwrap();
        assert_eq!(role("k-op", Some(&s)), Some(Role::Admin), "unlocked");
        let a = site.actor(&pc_access("k-op", Some(&s)), ip);
        assert!(a.unlocked.is_some() && a.session.as_deref() == Some(s.as_str()));
        assert_eq!(role("k-op", Some("not-a-session")), Some(Role::Operator));
        assert_eq!(
            role("k-adm", Some(&s)),
            Some(Role::Admin),
            "another PC's session doesn't count"
        );
        assert_eq!(
            site.actor(&pc_access("k-adm", Some(&s)), ip).unlocked,
            None,
            "another PC's session isn't its own"
        );
        // Full users: view only until someone signs in; then the user's own role.
        lock(&site.state).stored.access = AccessSetup::Users;
        lock(&site.state).sessions.clear();
        site.users()
            .set("vic", Some("password-vic"), Some(Role::Viewer))
            .unwrap();
        site.users()
            .set("ada", Some("password-ada"), Some(Role::Admin))
            .unwrap();
        assert_eq!(role("k-op", None), Some(Role::Viewer));
        assert_eq!(
            role("k-adm", None),
            Some(Role::Viewer),
            "nobody signed in: view only"
        );
        site.open_session(&op, Some("vic"));
        site.open_session(&adm, Some("vic"));
        let by_pc = |pc: &str| {
            lock(&site.state)
                .sessions
                .iter()
                .find(|(_, s)| s.pc == pc)
                .map(|(t, _)| t.clone())
                .unwrap()
        };
        let (so, sa) = (by_pc(&op), by_pc(&adm));
        let a = site.actor(&pc_access("k-op", Some(&so)), ip);
        assert_eq!(
            (a.role, a.user_role),
            (Some(Role::Viewer), Some(Role::Viewer)),
            "a viewer stays a viewer on an operator PC"
        );
        assert_eq!(a.user.as_deref(), Some("vic"));
        assert_eq!(
            role("k-adm", Some(&sa)),
            Some(Role::Viewer),
            "nor on an admin PC"
        );
        lock(&site.state).sessions.clear();
        site.open_session(&op, Some("ada"));
        let s = by_pc(&op);
        assert_eq!(
            role("k-op", Some(&s)),
            Some(Role::Admin),
            "an admin user is admin on an operator PC"
        );
        // Users that can't be read just now: nobody is the admin for that, a sign-in says to
        // try again, and the session is there once they can be.
        let users = std::fs::read_dir(&site.idn_dir)
            .unwrap()
            .map(|f| f.unwrap().path())
            .find(|f| std::fs::read_to_string(f).is_ok_and(|t| t.contains("ada")))
            .expect("the users' file");
        let kept = std::fs::read(&users).unwrap();
        std::fs::remove_file(&users).unwrap();
        std::fs::create_dir(&users).unwrap();
        assert_eq!(role("k-op", None), Some(Role::Viewer));
        assert_eq!(role("k-op", Some(&s)), Some(Role::Viewer));
        let e = site
            .sign_in(
                &site.actor(&pc_access("k-op", None), ip),
                ip,
                "ada",
                "password-ada",
            )
            .unwrap_err();
        assert_eq!(e.code, ErrorCode::Unavailable, "{}", e.message);
        assert!(e.message.ends_with("Try again in a moment."));
        std::fs::remove_dir(&users).unwrap();
        // Damaged, or gone: no admin user is left, and no PC is the admin for that.
        for lost in [Some(&b"\0\0\0\0"[..]), None] {
            match lost {
                Some(b) => std::fs::write(&users, b).unwrap(),
                None => _ = std::fs::remove_file(&users),
            }
            for (key, session) in [("k-op", None), ("k-adm", None), ("k-op", Some(s.as_str()))] {
                assert_eq!(role(key, session), Some(Role::Viewer), "{key}, {lost:?}");
            }
            let here = site.actor(&Access::Local, ip);
            assert_eq!(here.role, Some(Role::Admin));
        }
        assert!(site.status(&site.actor(&Access::Local, ip)).no_admin_user);
        std::fs::write(&users, kept).unwrap();
        assert_eq!(role("k-op", Some(&s)), Some(Role::Admin));
        assert!(!site.status(&site.actor(&Access::Local, ip)).no_admin_user);
        // The server machine is always admin.
        assert_eq!(site.actor(&Access::Local, ip).role, Some(Role::Admin));
        // Removed: the PC's sessions end, its key counts no more.
        let local = site.actor(&Access::Local, ip);
        let _ = site.drop_pc(&local, &op);
        assert!(lock(&site.state).sessions.is_empty());
        assert!(site.pc_of_key("k-op").is_none());
        std::fs::remove_dir_all(&data).ok();
    }

    /// A minted code works once and carries its role; it ends after its life.
    #[test]
    fn minted_codes_are_one_time_with_a_role() {
        let (site, data) = site();
        let m = Minted {
            code: "123456".into(),
            role: PcRole::Admin,
            made_by: "admin".into(),
            until: Instant::now() + Duration::from_secs(60),
        };
        lock(&site.state).minted.insert(1, m.clone());
        assert_eq!(site.minted_codes()[0].role, PcRole::Admin);
        assert_eq!(site.take_minted_code("654321"), None);
        assert_eq!(site.take_minted_code("123456"), Some(PcRole::Admin));
        assert_eq!(site.take_minted_code("123456"), None, "used up");
        lock(&site.state).minted.insert(
            2,
            Minted {
                until: Instant::now(),
                ..m
            },
        );
        assert_eq!(site.take_minted_code("123456"), None, "ended");
        assert!(site.minted_codes().is_empty());
        std::fs::remove_dir_all(&data).ok();
    }
}
