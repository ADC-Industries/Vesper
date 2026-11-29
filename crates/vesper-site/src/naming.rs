//! The site's name ("the church's site name"): Vesper's, as an IDN site has no name of its
//! own (IDN's site search shows the Site Manager host's name). Kept in `site.json` with this
//! server's site settings; until set, the server's name. Shown in `GET /api/v1/site`, set
//! with `PUT /api/v1/site/name`, and advertised over mDNS (TXT `site`) while this server runs
//! its own site ([`Site::advertised_name`]), so the Launchers of other PCs list the site by it.
//!
//! **Who may set it:** a site admin ([`super::Actor`]: the server machine when it is trusted, a
//! paired client by the access level). Also, during the Launcher's first-run setup, the server
//! machine itself without a key when the server doesn't trust it (`--no-trust-localhost`): only
//! a request the server would otherwise take for its machine (from loopback, addressed to a
//! local host name, not a web page from elsewhere: [`crate::auth::MachineRequest`]) and only
//! while the name was never set. Once set, by anyone, only admins change it. Every attempt is
//! audited (`siteName`).

use super::{Actor, Site, api_err, lock};
use idn_site_manager::users::Role;
use protocol::{ApiError, ErrorCode, SITE_NAME_MAX, SiteName, SitePart};
use serde_json::json;

/// A site name as typed: trimmed, 1 to [`SITE_NAME_MAX`] characters, no control characters.
pub fn clean_site_name(name: &str) -> Result<String, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("the site's name is empty".into());
    }
    if name.chars().count() > SITE_NAME_MAX {
        return Err(format!(
            "the site's name is at most {SITE_NAME_MAX} characters"
        ));
    }
    if name.chars().any(char::is_control) {
        return Err("the site's name has a control character (a line break, a tab)".into());
    }
    Ok(name.to_owned())
}

/// The largest `PUT /site/name` body taken (a name is at most [`SITE_NAME_MAX`] characters).
pub const NAME_BODY_MAX: usize = 4096;

/// A name as typed, for the audit: at most a little over [`SITE_NAME_MAX`] characters (a longer
/// one is cut, with its length in bytes), so a refused name can't grow the audit file by much.
fn audited_name(name: &str) -> serde_json::Value {
    const KEEP: usize = SITE_NAME_MAX + 4;
    if name.chars().count() <= KEEP {
        return json!({ "name": name });
    }
    let cut: String = name.chars().take(KEEP).collect();
    json!({ "name": format!("{cut}…"), "bytes": name.len() })
}

impl Site {
    /// The site's name, and whether it was set (`false`: the server's name).
    pub fn site_name(&self) -> (String, bool) {
        match &lock(&self.state).stored.site_name {
            Some(n) => (n.clone(), true),
            None => (self.name.clone(), false),
        }
    }

    /// The name this server advertises for its site (mDNS TXT `site`): while it runs its own
    /// site (its Site Manager designated and available), not while it is in another server's
    /// site.
    pub fn advertised_name(&self) -> Option<String> {
        let enabled = self.cfg.available && lock(&self.state).stored.enabled;
        enabled.then(|| self.site_name().0)
    }

    /// `PUT /api/v1/site/name`. `machine_first_run`: the request comes from the server machine
    /// without a key, which the server doesn't trust (see the module docs): allowed while the
    /// name was never set.
    pub fn set_site_name(
        &self,
        actor: &Actor,
        machine_first_run: bool,
        name: &str,
    ) -> Result<SiteName, ApiError> {
        let mut actor = actor.clone();
        if machine_first_run && actor.role.is_none() {
            actor.client = format!("{} (first-run setup)", crate::SERVER_MACHINE);
        }
        let detail = audited_name(name);
        let fail = |e: ApiError| {
            self.audit(&actor, "siteName", &detail, Some(&e.message));
            Err(e)
        };
        let name = match clean_site_name(name) {
            Ok(n) => n,
            Err(e) => return fail(api_err(ErrorCode::BadRequest, e)),
        };
        {
            let mut st = lock(&self.state);
            let first_run = machine_first_run && st.stored.site_name.is_none();
            if !first_run {
                drop(st);
                if let Err(e) = self.require(&actor, Role::Admin) {
                    let e = if machine_first_run {
                        api_err(
                            ErrorCode::Forbidden,
                            "the site already has a name: only a site admin changes it",
                        )
                    } else {
                        e
                    };
                    return fail(e);
                }
                st = lock(&self.state);
            }
            st.stored.site_name = Some(name.clone());
            self.save(&st);
        }
        self.audit(&actor, "siteName", &json!({ "name": name }), None);
        tracing::info!(name = %name, by = %actor.client, "the site's name was set");
        self.changed([SitePart::Status]);
        Ok(SiteName { name })
    }
}

#[cfg(test)]
mod tests {
    use super::{SITE_NAME_MAX, audited_name, clean_site_name};

    /// R11 B6-2: a refused name is audited cut, with its length.
    #[test]
    fn a_long_name_is_audited_cut() {
        assert_eq!(audited_name("Grace"), serde_json::json!({"name": "Grace"}));
        let long = "a".repeat(100_000);
        let d = audited_name(&long);
        assert_eq!(d["bytes"], 100_000);
        let cut = d["name"].as_str().unwrap();
        assert!(cut.chars().count() <= SITE_NAME_MAX + 5, "{cut}");
        assert!(cut.ends_with('…'));
        let wide = "é".repeat(SITE_NAME_MAX + 4);
        assert_eq!(
            audited_name(&wide)["name"],
            wide.as_str(),
            "characters, not bytes"
        );
    }

    #[test]
    fn site_names_are_trimmed_short_and_printable() {
        assert_eq!(
            clean_site_name("  Grace Fellowship ").unwrap(),
            "Grace Fellowship"
        );
        assert_eq!(
            clean_site_name("Église Saint-Jean").unwrap(),
            "Église Saint-Jean"
        );
        assert!(clean_site_name("").is_err());
        assert!(clean_site_name("   ").is_err());
        assert!(clean_site_name("Two\nlines").is_err());
        assert!(clean_site_name("Tab\there").is_err());
        assert!(clean_site_name("Bell\u{7}").is_err());
        let sixty = "é".repeat(60);
        assert_eq!(
            clean_site_name(&sixty).unwrap(),
            sixty,
            "characters, not bytes"
        );
        assert!(clean_site_name(&"a".repeat(61)).is_err());
        // Trimmed first: spaces around don't count.
        assert!(clean_site_name(&format!("  {}  ", "a".repeat(60))).is_ok());
    }
}
