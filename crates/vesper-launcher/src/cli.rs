//! The Launcher's command line, for a headless machine or a script:
//!
//! - `vesper-launcher join`: joins this machine to the site, through the running Launcher
//!   service's local API, as the wizard does ([`join`]);
//! - `vesper-launcher site create`: a headless server's new site: names it on the Vesper server
//!   on this machine and prints the pairing code for the first PC with the role it gives
//!   ([`create_site`]);
//! - `vesper-launcher leave`: leaves the site, through the running service ([`leave`]);
//! - `vesper-launcher status`: the site, the machine's role, each product's state and version,
//!   on a server the address of the site's pages for a browser ([`status`]);
//! - `vesper-launcher site info`: the site this machine is in, and with `--all` the other
//!   sites on the network ([`site_info`]);
//! - `vesper-launcher admin-password reset`: a new admin password for the site, set on the
//!   Vesper server on this machine (the reset only the server machine may do), read from
//!   standard input, never echoed ([`admin_password_reset`]).
//!
//! ```text
//! vesper-launcher join 482913 --server main-server.local --role display
//! vesper-launcher join                      # the only server found on the network; waits for an admin
//! vesper-launcher leave                     # asks first on a terminal; --yes in a script
//! vesper-launcher status --json
//! vesper-launcher site info --all
//! vesper-launcher site create               # asks for the site's name (a terminal)
//! vesper-launcher site create --name "Example Church" --json
//! vesper-launcher admin-password reset      # asks twice (a terminal); else one line on stdin
//! ```

use std::io::{BufRead, Write};
use std::time::{Duration, Instant};

/// What `join` is asked.
#[derive(Clone, Debug, Default)]
pub struct JoinArgs {
    /// The Launcher service's local API (`127.0.0.1:5556`).
    pub api: String,
    /// The site's server (`None`: the only Vesper server found on the network).
    pub server: Option<String>,
    /// The site's server's pairing code (`None`: wait for an admin's approval).
    pub code: Option<String>,
    /// The machine's role, set before joining (`presentation`, `display`).
    pub role: Option<String>,
    /// Wait for an admin's approval (otherwise return once the request is made).
    pub wait: bool,
    /// How long to wait for the approval (the pairing ends after 10 minutes anyway).
    pub wait_for: Duration,
}

fn call(
    api: &str,
    method: &str,
    path: &str,
    body: Option<serde_json::Value>,
) -> anyhow::Result<serde_json::Value> {
    call_for(api, method, path, body, Duration::from_secs(30))
}

/// [`call`] that may take up to `timeout`.
fn call_for(
    api: &str,
    method: &str,
    path: &str,
    body: Option<serde_json::Value>,
    timeout: Duration,
) -> anyhow::Result<serde_json::Value> {
    match ask(api, method, path, body, timeout)? {
        (s, v) if (200..300).contains(&s) => Ok(v),
        (_, v) => anyhow::bail!("{}", problem_of(&v)),
    }
}

/// `method path` to the Launcher service's local API: its status and JSON answer (an error
/// only when the service doesn't answer).
fn ask(
    api: &str,
    method: &str,
    path: &str,
    body: Option<serde_json::Value>,
    timeout: Duration,
) -> anyhow::Result<(u16, serde_json::Value)> {
    let body = body.map(|b| b.to_string());
    let r = crate::http::request(
        method,
        &format!("http://{api}/launcher/v1{path}"),
        &[("Content-Type", "application/json")],
        body.as_deref().map(str::as_bytes),
        timeout,
    )
    .map_err(|e| {
        anyhow::anyhow!("the Vesper Launcher service doesn't answer at {api} ({e}): is it running? (systemctl status vesper-launcher)")
    })?;
    let v = serde_json::from_slice(&r.body).unwrap_or_else(
        |_| serde_json::json!({"error": {"message": String::from_utf8_lossy(&r.body).trim()}}),
    );
    Ok((r.status, v))
}

/// An error answer's message.
fn problem_of(v: &serde_json::Value) -> String {
    v["error"]["message"]
        .as_str()
        .map(str::to_string)
        .unwrap_or_else(|| v.to_string())
}

/// The site this machine is in, as the service holds it (`GET /launcher/v1/site`); `None`
/// when it isn't in one.
fn this_site(api: &str) -> anyhow::Result<Option<protocol::LauncherSiteInfo>> {
    match ask(api, "GET", "/site", None, Duration::from_secs(30))? {
        (404, _) => Ok(None),
        (s, v) if (200..300).contains(&s) => Ok(Some(serde_json::from_value(v)?)),
        (_, v) => anyhow::bail!("{}", problem_of(&v)),
    }
}

/// A PC's role in the site, for people.
fn pc_role_name(r: Option<protocol::PcRole>) -> &'static str {
    match r {
        Some(protocol::PcRole::Admin) => "Admin",
        Some(protocol::PcRole::Operator) => "Operator",
        None => "not told",
    }
}

/// What `leave` is asked.
#[derive(Clone, Debug, Default)]
pub struct LeaveArgs {
    /// The Launcher service's local API (`127.0.0.1:5556`).
    pub api: String,
    /// Don't ask first (a script).
    pub yes: bool,
}

/// How long leaving may take: a display box's role run under way finishes its step first.
const LEAVE_TIMEOUT: Duration = Duration::from_secs(300);

/// `vesper-launcher leave`: leaves the site through the running service
/// (`POST /launcher/v1/leave`): the site's server is told (the PC's row and its keys go), the
/// machine's keys are forgotten (the Launcher's and the app keys it holds) and what needs a
/// site stops. On a terminal (`interactive`) it asks first unless `yes`; a script gives
/// `--yes`. Not in a site: a join waiting for approval is taken back, else nothing happens.
/// On the PC whose own Vesper server runs the site it refuses, saying why (nothing changes).
pub fn leave(
    a: &LeaveArgs,
    input: &mut dyn BufRead,
    interactive: bool,
    out: &mut dyn Write,
) -> anyhow::Result<()> {
    let Some(site) = this_site(&a.api)? else {
        let setup = call(&a.api, "GET", "/setup", None)?;
        if setup["join"]["state"] == "waiting" {
            call(&a.api, "DELETE", "/setup/join", None)?;
            writeln!(
                out,
                "This machine isn't in a site: its join waiting for approval at {} was taken back.",
                setup["join"]["serverName"].as_str().unwrap_or_default()
            )?;
        } else {
            writeln!(out, "This machine isn't in a site: nothing to leave.")?;
        }
        return Ok(());
    };
    // The site runs on this PC: leaving can't work (it would join again by itself), so it
    // isn't asked; the same words as the window's (and the service's `409 siteRunHere`).
    let ov = call(&a.api, "GET", "/overview", None)?;
    if let Ok(here) = serde_json::from_value::<protocol::ErrorSite>(ov["siteHere"].clone()) {
        anyhow::bail!("{}", protocol::site_run_here_message(&here));
    }
    if !a.yes {
        anyhow::ensure!(
            interactive,
            "leaving the site \"{}\" from a script: give --yes",
            site.site_name
        );
        write!(
            out,
            "Leave the site \"{}\" (server {} at {})? This machine forgets its keys (the Launcher's and the app keys it holds), the site's server removes this PC, and what needs a site stops. [y/N] ",
            site.site_name, site.server_name, site.address
        )?;
        out.flush()?;
        let answer = read_line(input)?.unwrap_or_default();
        if !matches!(answer.trim().to_lowercase().as_str(), "y" | "yes") {
            writeln!(out, "Not left.")?;
            return Ok(());
        }
    }
    let v = call_for(
        &a.api,
        "POST",
        "/leave",
        Some(serde_json::json!({})),
        LEAVE_TIMEOUT,
    )?;
    let left: protocol::LauncherLeft = serde_json::from_value(v)?;
    writeln!(
        out,
        "Left the site \"{}\": this machine's keys are forgotten.",
        left.site_name.as_deref().unwrap_or(&site.site_name)
    )?;
    if left.server_told {
        writeln!(
            out,
            "The site's server removed this PC (its keys are revoked there)."
        )?;
    }
    if !left.stopped.is_empty() {
        writeln!(
            out,
            "Stopped, as it needs a site: {} (joining a site again sets it up again).",
            left.stopped.join(", ")
        )?;
    }
    if let Some(p) = &left.problem {
        writeln!(out, "Note: {p}.")?;
    }
    Ok(())
}

/// What `status` is asked.
#[derive(Clone, Debug, Default)]
pub struct StatusArgs {
    /// The Launcher service's local API (`127.0.0.1:5556`).
    pub api: String,
    /// Only JSON ([`StatusJson`]), for a script.
    pub json: bool,
}

/// `vesper-launcher status --json`.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StatusJson {
    /// The site this machine is in (`null`: none).
    pub site: Option<protocol::LauncherSiteInfo>,
    /// Joining: `joined`, `waiting` (for an admin's approval) or `notJoined`.
    pub join: String,
    /// What this PC does (`both`, `operator`, `server`, `display`; `null`: not chosen).
    pub role: Option<String>,
    /// Its name.
    pub role_name: Option<String>,
    /// The Launcher's version.
    pub launcher_version: String,
    /// Each product the Launcher manages.
    pub products: Vec<ProductStatus>,
    /// The site's pages on the Vesper server here, for any web browser (`null`: no server).
    #[serde(default)]
    pub admin_url: Option<String>,
    /// What this PC still needs, for people (an app that couldn't be installed yet).
    #[serde(default)]
    pub notes: Vec<String>,
}

/// A product in [`StatusJson`].
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProductStatus {
    /// Its ID (`vesper`, `vesper-oriel`, …).
    pub product: String,
    /// Its name.
    pub name: String,
    /// Installed on this machine.
    pub installed: bool,
    /// The installed version.
    pub version: Option<String>,
    /// What it is doing (`running`, `stopped`, `installed`, …: `LauncherProduct.state`).
    pub state: protocol::ProductState,
}

/// A product's state, for people.
fn state_words(p: &ProductStatus) -> &'static str {
    use protocol::ProductState as S;
    if !p.installed {
        return "not installed";
    }
    match p.state {
        S::Running => "running",
        S::Stopped => "stopped",
        S::Starting => "starting",
        S::Updating => "updating",
        S::RollingBack => "rolling back",
        S::Failed => "failed",
        S::Installed => "installed",
        S::NeedsClose => "update waiting until it is closed",
        S::Unknown => "unknown",
    }
}

/// `vesper-launcher status`: the site this machine is in (or none), its role, and each
/// product's state and version, from the running service (`GET /launcher/v1/overview`,
/// `GET /launcher/v1/site`).
pub fn status(a: &StatusArgs, out: &mut dyn Write) -> anyhow::Result<StatusJson> {
    let ov = call(&a.api, "GET", "/overview", None)?;
    let site = this_site(&a.api)?;
    let report: protocol::LauncherReport = serde_json::from_value(ov["status"].clone())?;
    let setup = &ov["setup"];
    let role = setup["role"].as_str().map(str::to_string);
    let role_name = role.as_deref().map(|r| {
        crate::machine::ROLES
            .iter()
            .find(|d| d.id == r)
            .map_or_else(|| r.to_string(), |d| d.name.to_string())
    });
    let s = StatusJson {
        site,
        join: setup["join"]["state"]
            .as_str()
            .unwrap_or("notJoined")
            .to_string(),
        role,
        role_name,
        launcher_version: report.launcher_version.clone(),
        products: report
            .products
            .iter()
            .map(|p| ProductStatus {
                product: p.product.clone(),
                name: p.name.clone(),
                // (A product installed outside the Launcher whose version isn't known yet
                // still runs.)
                installed: p.version.is_some()
                    || matches!(
                        p.state,
                        protocol::ProductState::Running | protocol::ProductState::Installed
                    ),
                version: p.version.clone(),
                state: p.state,
            })
            .collect(),
        admin_url: ov["adminUrl"].as_str().map(str::to_string),
        notes: {
            let run = &ov["run"];
            let mut notes: Vec<String> =
                serde_json::from_value(run["notes"].clone()).unwrap_or_default();
            let missing = run["missing"].as_array().into_iter().flatten();
            notes.extend(missing.filter_map(|m| Some(m["note"].as_str()?.to_string())));
            notes
        },
    };
    if a.json {
        writeln!(out, "{}", serde_json::to_string(&s)?)?;
        return Ok(s);
    }
    let site_line = match (&s.site, s.join.as_str()) {
        (Some(i), _) => format!(
            "{} (server {} at {}), this PC as {}",
            i.site_name,
            i.server_name,
            i.address,
            pc_role_name(i.role)
        ),
        (None, "waiting") => format!(
            "none yet: waiting for an admin's approval at {}",
            setup["join"]["serverName"].as_str().unwrap_or_default()
        ),
        (None, _) => "none (join one with: vesper-launcher join)".to_string(),
    };
    writeln!(out, "Site:      {site_line}")?;
    let services: Vec<&str> = setup["roles"]
        .as_array()
        .map(|r| r.iter().filter_map(|x| x.as_str()).collect())
        .unwrap_or_default();
    let role_line = match (&s.role_name, services.is_empty()) {
        (Some(n), _) => n.clone(),
        (None, false) => services.join(", "),
        (None, true) => "none chosen".to_string(),
    };
    writeln!(out, "Role:      {role_line}")?;
    writeln!(out, "Launcher:  {}", s.launcher_version)?;
    if let Some(u) = &s.admin_url {
        writeln!(out, "Site page: {u} (Vesper Site Manager in a web browser)")?;
    }
    for n in &s.notes {
        writeln!(out, "Note:      {n}")?;
    }
    if s.products.is_empty() {
        writeln!(out, "Products:  none")?;
        return Ok(s);
    }
    writeln!(out, "Products:")?;
    let width = s
        .products
        .iter()
        .map(|p| p.name.chars().count())
        .max()
        .unwrap_or(0);
    for p in &s.products {
        writeln!(
            out,
            "  {:<width$}  {:<12}  {}",
            p.name,
            p.version.as_deref().unwrap_or("-"),
            state_words(p)
        )?;
    }
    Ok(s)
}

/// What `site info` is asked.
#[derive(Clone, Debug, Default)]
pub struct SiteInfoArgs {
    /// The Launcher service's local API (`127.0.0.1:5556`).
    pub api: String,
    /// Also every other site seen on the network.
    pub all: bool,
    /// Only JSON ([`SiteInfoJson`]), for a script.
    pub json: bool,
}

/// `vesper-launcher site info --json`.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SiteInfoJson {
    /// The site this machine is in (`null`: none).
    pub site: Option<protocol::LauncherSiteInfo>,
    /// With `--all`: every other site seen on the network.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub others: Option<Vec<OtherSite>>,
    /// With `--all`: why the network couldn't be looked at.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
}

/// Another site seen on the network (mDNS), in [`SiteInfoJson`].
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OtherSite {
    /// The site's name.
    pub name: String,
    /// Its server's name.
    pub server: String,
    /// Its server's address, `host:port`.
    pub address: String,
}

/// The sites in `GET /launcher/v1/sites`' answer other than this machine's site (`own`: the
/// ID of the server it joined through, and the site's name): the servers that run a site of
/// their own (a server in another server's site, this one's included, advertises none). The
/// mDNS record carries no site ID. Joined through the site's server (it advertises the site),
/// this site is left out by that server's ID, and another site of the same name is listed.
/// Joined through a member server (it advertises no site, or isn't seen), the site's real
/// server has another ID: this site is then left out by its name.
fn other_sites(found: &serde_json::Value, own: Option<(&str, &str)>) -> Vec<OtherSite> {
    let list = found.as_array().map(Vec::as_slice).unwrap_or_default();
    let through_site_server = own.is_some_and(|(id, _)| {
        list.iter()
            .any(|s| s["id"].as_str() == Some(id) && s["site"].is_string())
    });
    let mut v: Vec<OtherSite> = list
        .iter()
        .filter(|s| {
            own.is_none_or(|(id, name)| {
                s["id"].as_str() != Some(id)
                    && (through_site_server || s["site"].as_str() != Some(name))
            })
        })
        .filter_map(|s| {
            let url = s["url"].as_str()?;
            Some(OtherSite {
                name: s["site"].as_str()?.to_string(),
                server: s["name"].as_str().unwrap_or_default().to_string(),
                address: crate::roles::url_host_port(url).to_string(),
            })
        })
        .collect();
    v.sort_by(|a, b| (&a.name, &a.server).cmp(&(&b.name, &b.server)));
    v
}

/// `vesper-launcher site info`: the site this machine is in (its name, the site's server and
/// its address, this PC's id and role, the keys held, when it joined and last reached the
/// server), from the running service (`GET /launcher/v1/site`); with `all`, every other site
/// seen on the network too (`GET /launcher/v1/sites`).
pub fn site_info(a: &SiteInfoArgs, out: &mut dyn Write) -> anyhow::Result<SiteInfoJson> {
    let site = this_site(&a.api)?;
    let mut info = SiteInfoJson {
        site,
        others: None,
        problem: None,
    };
    if a.all {
        match call(&a.api, "GET", "/sites", None) {
            Ok(found) => {
                let own = info
                    .site
                    .as_ref()
                    .map(|s| (s.server_id.as_str(), s.site_name.as_str()));
                info.others = Some(other_sites(&found, own));
            }
            Err(e) => info.problem = Some(format!("can't look for sites on the network: {e}")),
        }
    }
    if a.json {
        writeln!(out, "{}", serde_json::to_string(&info)?)?;
        return Ok(info);
    }
    match &info.site {
        Some(s) => {
            writeln!(out, "Site:          {}", s.site_name)?;
            writeln!(out, "Server:        {}", s.server_name)?;
            writeln!(out, "Address:       {}", s.address)?;
            writeln!(
                out,
                "This PC:       {}, role {}",
                s.pc_id,
                pc_role_name(s.role)
            )?;
            let mut keys = vec![format!("Launcher ({})", s.launcher_key)];
            for k in &s.app_keys {
                keys.push(format!("{} ({})", k.app.name(), k.key_id));
            }
            writeln!(out, "Keys held:     {}", keys.join(", "))?;
            writeln!(out, "Joined:        {}", s.joined_at)?;
            writeln!(
                out,
                "Last reached:  {}",
                s.last_reached
                    .as_deref()
                    .unwrap_or("not since the Launcher service started")
            )?;
        }
        None => writeln!(
            out,
            "This machine isn't in a site (join one with: vesper-launcher join)."
        )?,
    }
    if a.all {
        writeln!(out)?;
        match (&info.others, &info.problem) {
            (Some(o), _) if o.is_empty() => {
                writeln!(out, "Other sites on the network: none found.")?
            }
            (Some(o), _) => {
                writeln!(out, "Other sites on the network:")?;
                let w = o.iter().map(|s| s.name.chars().count()).max().unwrap_or(0);
                let ws = o
                    .iter()
                    .map(|s| s.server.chars().count())
                    .max()
                    .unwrap_or(0);
                for s in o {
                    writeln!(
                        out,
                        "  {:<w$}  server {:<ws$}  {}",
                        s.name, s.server, s.address
                    )?;
                }
            }
            (None, Some(p)) => writeln!(out, "Other sites on the network: {p}")?,
            (None, None) => {}
        }
    }
    Ok(info)
}

/// The site's server to join: the one given, else the only Vesper server on the network.
fn pick_server(a: &JoinArgs, out: &mut dyn Write) -> anyhow::Result<String> {
    if let Some(s) = &a.server {
        return Ok(s.clone());
    }
    writeln!(out, "Looking for Vesper servers on the network…")?;
    let found = protocol::discover::discover(Duration::from_secs(2)).map_err(|e| {
        anyhow::anyhow!("can't look for servers on the network: {e}; give --server")
    })?;
    let urls: Vec<(String, String)> = found
        .into_iter()
        .filter_map(|s| Some((s.name.clone(), s.base_url()?)))
        .collect();
    match urls.as_slice() {
        [] => anyhow::bail!(
            "no Vesper server answered on the network: give the site's server with --server NAME-OR-ADDRESS"
        ),
        [(name, url)] => {
            writeln!(out, "Found {name} at {url}.")?;
            Ok(url.clone())
        }
        many => anyhow::bail!(
            "several Vesper servers are on the network; say which is the site's server with --server:\n{}",
            many.iter()
                .map(|(n, u)| format!("  {n}  {u}"))
                .collect::<Vec<_>>()
                .join("\n")
        ),
    }
}

/// `vesper-launcher join`: sets the role (if given), joins, waits for the answer (if asked),
/// and marks the first-run setup done. Messages for people go to `out`.
pub fn join(a: &JoinArgs, out: &mut dyn Write) -> anyhow::Result<()> {
    if let Some(role) = &a.role {
        call(
            &a.api,
            "PUT",
            "/setup",
            Some(serde_json::json!({"roles": [role]})),
        )?;
        writeln!(out, "This machine's role: {role}.")?;
    }
    let state = call(&a.api, "GET", "/setup", None)?;
    if state["join"]["state"] == "joined" {
        writeln!(
            out,
            "This machine is in the site already ({}). To join another, leave it first: vesper-launcher leave",
            state["join"]["serverName"].as_str().unwrap_or_default(),
        )?;
        call(
            &a.api,
            "PUT",
            "/setup",
            Some(serde_json::json!({"done": true})),
        )?;
        return Ok(());
    }
    let server = pick_server(a, out)?;
    let code = a
        .code
        .as_deref()
        .map(|c| c.chars().filter(|c| !c.is_whitespace()).collect::<String>());
    let mut v = call(
        &a.api,
        "POST",
        "/setup/join",
        Some(serde_json::json!({"server": server, "code": code})),
    )?;
    let deadline = Instant::now() + a.wait_for;
    let mut said = false;
    loop {
        let j = &v["join"];
        match j["state"].as_str() {
            Some("joined") => {
                call(
                    &a.api,
                    "PUT",
                    "/setup",
                    Some(serde_json::json!({"done": true})),
                )?;
                writeln!(
                    out,
                    "Joined the site at {} ({}): this machine reports there and gets its updates from it.",
                    j["serverName"].as_str().unwrap_or_default(),
                    j["server"].as_str().unwrap_or_default()
                )?;
                if a.role.as_deref() == Some("display") {
                    writeln!(
                        out,
                        "The Launcher now sets this machine up as a display box (its IDN Node joins the site too); see the progress with: vesper-launcher join, or its window."
                    )?;
                }
                return Ok(());
            }
            Some("waiting") => {
                if !said {
                    writeln!(
                        out,
                        "Waiting for an admin to approve \"Vesper Launcher – {}\" in Vesper Site Manager ▸ Devices at {}…",
                        v["machineName"].as_str().unwrap_or_default(),
                        j["serverName"].as_str().unwrap_or_default()
                    )?;
                    said = true;
                }
                if !a.wait {
                    writeln!(
                        out,
                        "(Not waiting: see where it stands with: vesper-launcher status)"
                    )?;
                    return Ok(());
                }
                anyhow::ensure!(
                    Instant::now() < deadline,
                    "no answer from the site yet; it is still waiting (cancel with: vesper-launcher leave)"
                );
                std::thread::sleep(Duration::from_secs(2));
                v = call(&a.api, "GET", "/setup", None)?;
            }
            _ => anyhow::bail!(
                "{}",
                j["problem"]
                    .as_str()
                    .unwrap_or("the site's server didn't take this machine")
            ),
        }
    }
}

/// The Vesper server on this machine, by default.
pub const LOCAL_SERVER: &str = "http://127.0.0.1:5555";

/// What `site create` is asked.
#[derive(Clone, Debug, Default)]
pub struct SiteArgs {
    /// The Vesper server on this machine (`http://127.0.0.1:5555`).
    pub server: String,
    /// The new site's name (`None`: asked, on a terminal).
    pub name: Option<String>,
    /// The name or address other PCs reach this server by (`None`: this machine's host name).
    pub host: Option<String>,
    /// Only the result, as JSON (`{site, code}`), for a script.
    pub json: bool,
}

/// The reason a request to the server on this machine failed, for people.
fn local_problem(server: &str, e: vesper_client::ClientError) -> anyhow::Error {
    match e {
        vesper_client::ClientError::Unreachable(_) => anyhow::anyhow!(
            "no Vesper server answers at {server}: is it running? (systemctl status vesper)"
        ),
        vesper_client::ClientError::Api {
            status: 401 | 403,
            message,
            ..
        } => anyhow::anyhow!(
            "the Vesper server at {server} refused ({message}); run this on the server machine itself (a server started with --no-trust-localhost doesn't take it)"
        ),
        e => anyhow::anyhow!("the Vesper server at {server}: {e}"),
    }
}

/// Reads one line (without its line end); `None` at the end of the input.
fn read_line(input: &mut dyn BufRead) -> anyhow::Result<Option<String>> {
    let mut line = String::new();
    if input.read_line(&mut line)? == 0 {
        return Ok(None);
    }
    Ok(Some(line.trim_end_matches(['\r', '\n']).to_string()))
}

/// `host` with `server`'s port, as other PCs reach it.
fn reach(server: &str, host: &str) -> (String, u16) {
    let port = server
        .rsplit_once(':')
        .and_then(|(_, p)| p.trim_end_matches('/').parse().ok())
        .unwrap_or(protocol::DEFAULT_PORT);
    (host.to_string(), port)
}

/// `vesper-launcher site create`: names the new site on the Vesper server on this machine
/// (once: a site named already keeps its name) and prints the pairing code for the first PC,
/// with the role it gives ("Admin, until the site is set up") and how to use it. On a terminal
/// (`interactive`) the name is asked when not given. The code printed.
pub fn create_site(
    a: &SiteArgs,
    input: &mut dyn BufRead,
    interactive: bool,
    out: &mut dyn Write,
) -> anyhow::Result<protocol::SitePairingCode> {
    let server = a.server.trim_end_matches('/').to_string();
    let local = vesper_client::Client::new(&server);
    let status: serde_json::Value = local.get("/site").map_err(|e| local_problem(&server, e))?;
    if status["enabled"] == false {
        anyhow::bail!(
            "the Vesper server at {server} is in another server's site: a new site is made on a server that isn't in one (leave that site first)"
        );
    }
    if status["running"] == false {
        anyhow::bail!(
            "the site on the Vesper server at {server} isn't running: {}",
            status["error"].as_str().unwrap_or("see its log")
        );
    }
    let site_name = if status["nameSet"] == true {
        let name = status["name"].as_str().unwrap_or_default().to_string();
        if !a.json {
            writeln!(out, "The site is named \"{name}\" already (kept).")?;
        }
        name
    } else {
        let name = match a.name.as_deref().map(str::trim).filter(|n| !n.is_empty()) {
            Some(n) => n.to_string(),
            None if interactive => loop {
                write!(
                    out,
                    "Name for the new site (people see it, e.g. the church's name): "
                )?;
                out.flush()?;
                let Some(n) = read_line(input)? else {
                    anyhow::bail!("no name given");
                };
                let n = n.trim();
                if n.is_empty() || n.chars().count() > protocol::SITE_NAME_MAX {
                    writeln!(
                        out,
                        "Type a name of 1 to {} characters.",
                        protocol::SITE_NAME_MAX
                    )?;
                    continue;
                }
                break n.to_string();
            },
            None => anyhow::bail!("give the new site's name with --name"),
        };
        match local.name_site(&name) {
            Ok(n) => n.name,
            Err(vesper_client::ClientError::Api {
                status: 400,
                message,
                ..
            }) => anyhow::bail!("that name can't be used: {message}"),
            Err(e) => return Err(local_problem(&server, e)),
        }
    };
    let code = local
        .pairing_code()
        .map_err(|e| local_problem(&server, e))?;
    if a.json {
        writeln!(
            out,
            "{}",
            serde_json::json!({"site": site_name, "code": code})
        )?;
        return Ok(code);
    }
    let host = a
        .host
        .clone()
        .unwrap_or_else(|| gethostname::gethostname().to_string_lossy().into_owned());
    let (host, port) = reach(&server, &host);
    let digits: String = code.code.chars().filter(|c| c.is_ascii_digit()).collect();
    let shown = if digits.len() == 6 {
        format!("{} {}", &digits[..3], &digits[3..])
    } else {
        code.code.clone()
    };
    let role = match code.role {
        protocol::PcRole::Admin if status["setup"]["setUp"] != true => {
            "Admin, until the site is set up"
        }
        protocol::PcRole::Admin => "Admin",
        protocol::PcRole::Operator => "Operator",
    };
    writeln!(out, "The site \"{site_name}\" runs on this server.")?;
    writeln!(out)?;
    writeln!(out, "Pairing code for the first PC:  {shown}")?;
    writeln!(out, "  Role it gives: {role}")?;
    writeln!(
        out,
        "  Valid for {} more minutes; a new one comes once it is used, every 10 minutes, and after 10 wrong tries (run this again to see the current one).",
        code.expires_in_seconds.div_ceil(60)
    )?;
    writeln!(out)?;
    writeln!(out, "Use it on the first PC:")?;
    writeln!(
        out,
        "  - a PC with the Vesper Launcher: choose to join a site, server {host}, and type the code (headless: vesper-launcher join {digits} --server {host})"
    )?;
    writeln!(
        out,
        "  - Oriel: connect to a site, server {host}, and type the code"
    )?;
    writeln!(
        out,
        "  - later, Vesper Site Manager on a PC, or in a web browser: http://{host}:{port}/admin/"
    )?;
    Ok(code)
}

/// Reads a password: on a terminal without echoing it (asked twice), else one line of `input`.
fn read_password(
    input: &mut dyn BufRead,
    interactive: bool,
    out: &mut dyn Write,
) -> anyhow::Result<String> {
    if !interactive {
        return read_line(input)?.ok_or_else(|| anyhow::anyhow!("no password on standard input"));
    }
    let mut ask = |prompt: &str, out: &mut dyn Write| -> anyhow::Result<String> {
        write!(out, "{prompt}")?;
        out.flush()?;
        let p = {
            let _off = no_echo::Echo::off();
            read_line(input)?
        };
        writeln!(out)?;
        p.ok_or_else(|| anyhow::anyhow!("no password given"))
    };
    let first = ask(
        &format!(
            "New admin password ({} characters or more): ",
            protocol::ADMIN_PASSWORD_MIN_CHARS
        ),
        out,
    )?;
    let again = ask("The same again: ", out)?;
    anyhow::ensure!(first == again, "the two passwords aren't the same");
    Ok(first)
}

/// Why the admin password wasn't reset ([`reset_admin_password`]).
#[derive(Debug)]
pub enum AdminPasswordError {
    /// Shorter than [`protocol::ADMIN_PASSWORD_MIN_CHARS`]: nothing was sent.
    TooShort,
    /// The server refused the password (`400`, `429`): its words.
    Refused(String),
    /// The server didn't take a reset from here (`401`, `403`: not its own machine, or started
    /// with `--no-trust-localhost`).
    NotLocal(String),
    /// No Vesper server answers there.
    Unreachable,
    /// Anything else.
    Other(String),
}

impl std::fmt::Display for AdminPasswordError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::TooShort => write!(
                f,
                "the admin password needs {} characters or more",
                protocol::ADMIN_PASSWORD_MIN_CHARS
            ),
            Self::Refused(m) => write!(f, "the server refused it: {m}"),
            Self::NotLocal(m) => write!(f, "the Vesper server refused ({m})"),
            Self::Unreachable => write!(f, "no Vesper server answers on this machine"),
            Self::Other(m) => write!(f, "{m}"),
        }
    }
}

impl std::error::Error for AdminPasswordError {}

/// Sets a new admin password for the site on the Vesper server at `server` (this machine's:
/// `PUT /api/v1/site/admin-password` without the current one, which the server takes only from
/// its own machine). The command line's `admin-password reset` and the Launcher window's reset
/// button (`POST /launcher/v1/admin-password/reset`) both use it.
pub fn reset_admin_password(server: &str, password: String) -> Result<(), AdminPasswordError> {
    if password.chars().count() < protocol::ADMIN_PASSWORD_MIN_CHARS {
        return Err(AdminPasswordError::TooShort);
    }
    vesper_client::Client::new(server.trim_end_matches('/'))
        .set_admin_password(&protocol::SetAdminPassword {
            current: None,
            password,
        })
        .map_err(|e| match e {
            vesper_client::ClientError::Api {
                status: 400 | 429,
                message,
                ..
            } => AdminPasswordError::Refused(message),
            vesper_client::ClientError::Api {
                status: 401 | 403,
                message,
                ..
            } => AdminPasswordError::NotLocal(message),
            vesper_client::ClientError::Unreachable(_) => AdminPasswordError::Unreachable,
            e => AdminPasswordError::Other(e.to_string()),
        })
}

/// `vesper-launcher admin-password reset`: sets a new admin password for the site on the
/// Vesper server at `server` ([`reset_admin_password`]). The password comes from `input`: asked
/// twice without echo on a terminal (`interactive`), else its first line.
pub fn admin_password_reset(
    server: &str,
    input: &mut dyn BufRead,
    interactive: bool,
    out: &mut dyn Write,
) -> anyhow::Result<()> {
    let server = server.trim_end_matches('/');
    let password = read_password(input, interactive, out)?;
    reset_admin_password(server, password).map_err(|e| match e {
        AdminPasswordError::Unreachable => anyhow::anyhow!(
            "no Vesper server answers at {server}: is it running? (systemctl status vesper)"
        ),
        AdminPasswordError::NotLocal(message) => anyhow::anyhow!(
            "the Vesper server at {server} refused ({message}); run this on the server machine itself (a server started with --no-trust-localhost doesn't take it)"
        ),
        e => anyhow::anyhow!("{e}"),
    })?;
    writeln!(
        out,
        "The admin password was reset. PCs unlocked with the old one are locked."
    )?;
    Ok(())
}

/// The terminal's echo turned off while a password is typed.
mod no_echo {
    /// The terminal's (standard input's) echo turned off; put back when dropped.
    pub struct Echo {
        #[cfg(unix)]
        was: Option<libc::termios>,
        #[cfg(windows)]
        was: Option<u32>,
    }

    #[cfg(unix)]
    impl Echo {
        /// Turns the echo off.
        pub fn off() -> Echo {
            // SAFETY: tcgetattr fills the struct it is given; standard input's descriptor is 0.
            let mut t: libc::termios = unsafe { std::mem::zeroed() };
            if unsafe { libc::tcgetattr(0, &mut t) } != 0 {
                return Echo { was: None };
            }
            let was = t;
            t.c_lflag &= !libc::ECHO;
            // SAFETY: a termios read from the same descriptor, changed in one flag.
            if unsafe { libc::tcsetattr(0, libc::TCSANOW, &t) } != 0 {
                return Echo { was: None };
            }
            Echo { was: Some(was) }
        }
    }

    #[cfg(unix)]
    impl Drop for Echo {
        fn drop(&mut self) {
            if let Some(t) = &self.was {
                // SAFETY: the settings read before, put back.
                unsafe { libc::tcsetattr(0, libc::TCSANOW, t) };
            }
        }
    }

    #[cfg(windows)]
    mod console {
        use std::ffi::c_void;
        pub const STD_INPUT_HANDLE: u32 = -10i32 as u32;
        pub const ENABLE_ECHO_INPUT: u32 = 0x0004;
        #[link(name = "kernel32")]
        unsafe extern "system" {
            pub fn GetStdHandle(which: u32) -> *mut c_void;
            pub fn GetConsoleMode(handle: *mut c_void, mode: *mut u32) -> i32;
            pub fn SetConsoleMode(handle: *mut c_void, mode: u32) -> i32;
        }
    }

    #[cfg(windows)]
    impl Echo {
        /// Turns the echo off.
        pub fn off() -> Echo {
            use console::*;
            // SAFETY: the console calls take the process's own standard input handle and a
            // mode word they fill or read.
            unsafe {
                let h = GetStdHandle(STD_INPUT_HANDLE);
                let mut mode = 0u32;
                if h.is_null() || GetConsoleMode(h, &mut mode) == 0 {
                    return Echo { was: None };
                }
                if SetConsoleMode(h, mode & !ENABLE_ECHO_INPUT) == 0 {
                    return Echo { was: None };
                }
                Echo { was: Some(mode) }
            }
        }
    }

    #[cfg(windows)]
    impl Drop for Echo {
        fn drop(&mut self) {
            if let Some(mode) = self.was {
                // SAFETY: as in `off`: the mode read before, put back.
                unsafe {
                    let h = console::GetStdHandle(console::STD_INPUT_HANDLE);
                    console::SetConsoleMode(h, mode);
                }
            }
        }
    }

    #[cfg(not(any(unix, windows)))]
    impl Echo {
        /// Nothing to turn off here.
        pub fn off() -> Echo {
            Echo {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn other_pcs_reach_the_server_on_its_port() {
        assert_eq!(
            reach("http://127.0.0.1:5555", "main-server"),
            ("main-server".to_string(), 5555)
        );
        assert_eq!(reach("http://127.0.0.1:8080/", "x").1, 8080);
        assert_eq!(reach("http://localhost", "x").1, protocol::DEFAULT_PORT);
    }

    #[test]
    fn other_sites_leave_out_this_ones_and_servers_without_a_site() {
        let found = serde_json::json!([
            {"id": "srv-1", "name": "Main Server", "site": "Example Church", "url": "http://192.0.2.10:5555"},
            // Another site that happens to have this one's name: listed.
            {"id": "srv-5", "name": "Second Server", "site": "Example Church", "url": "http://192.0.2.11:5555"},
            {"id": "srv-2", "name": "Chapel Server", "site": "Chapel Site", "url": "http://192.0.2.30:5555"},
            {"id": "srv-3", "name": "Show Box", "site": null, "url": "http://192.0.2.31:5555"},
            {"id": "srv-4", "name": "Annex", "site": "Annex Site", "url": "http://[2001:db8::4]:8080"},
        ]);
        let others = other_sites(&found, Some(("srv-1", "Example Church")));
        assert_eq!(
            others,
            [
                OtherSite {
                    name: "Annex Site".into(),
                    server: "Annex".into(),
                    address: "[2001:db8::4]:8080".into()
                },
                OtherSite {
                    name: "Chapel Site".into(),
                    server: "Chapel Server".into(),
                    address: "192.0.2.30:5555".into()
                },
                OtherSite {
                    name: "Example Church".into(),
                    server: "Second Server".into(),
                    address: "192.0.2.11:5555".into()
                },
            ]
        );
        assert_eq!(
            other_sites(&found, None).len(),
            4,
            "not in a site: every site"
        );
        assert!(other_sites(&serde_json::json!({}), None).is_empty());

        // Review 4: joined through a member server (srv-3 advertises no site): the site's
        // own server (srv-1, another ID) isn't listed as another site.
        let names = |o: Vec<OtherSite>| o.into_iter().map(|s| s.server).collect::<Vec<_>>();
        assert_eq!(
            names(other_sites(&found, Some(("srv-3", "Example Church")))),
            ["Annex", "Chapel Server"]
        );
        // The member isn't seen at all: the same.
        assert_eq!(
            names(other_sites(&found, Some(("srv-9", "Example Church")))),
            ["Annex", "Chapel Server"]
        );
    }

    #[test]
    fn product_states_read_as_words() {
        let p = |version: Option<&str>, state| ProductStatus {
            product: "vesper".into(),
            name: "Vesper".into(),
            installed: version.is_some(),
            version: version.map(str::to_string),
            state,
        };
        use protocol::ProductState as S;
        assert_eq!(state_words(&p(Some("0.5.0"), S::Running)), "running");
        assert_eq!(
            state_words(&p(Some("0.5.0"), S::RollingBack)),
            "rolling back"
        );
        assert_eq!(state_words(&p(None, S::Stopped)), "not installed");
    }

    #[test]
    fn a_password_from_a_script_is_one_line() {
        let mut input = std::io::Cursor::new(b"correct horse\nignored\n".to_vec());
        assert_eq!(
            read_password(&mut input, false, &mut Vec::new()).unwrap(),
            "correct horse"
        );
        let mut empty = std::io::Cursor::new(Vec::new());
        assert!(read_password(&mut empty, false, &mut Vec::new()).is_err());
    }
}
