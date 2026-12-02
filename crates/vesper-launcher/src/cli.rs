//! The Launcher's command line, for a headless machine or a script:
//!
//! - `vesper-launcher join`: joins this machine to the site, through the running Launcher
//!   service's local API, as the wizard does ([`join`]);
//! - `vesper-launcher site create`: a headless server's new site: names it on the Vesper server
//!   on this machine and prints the pairing code for the first PC with the role it gives
//!   ([`create_site`]);
//! - `vesper-launcher admin-password reset`: a new admin password for the site, set on the
//!   Vesper server on this machine (the reset only the server machine may do), read from
//!   standard input, never echoed ([`admin_password_reset`]).
//!
//! ```text
//! vesper-launcher join 482913 --server main-server.local --role display
//! vesper-launcher join                      # the only server found on the network; waits for an admin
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
    let body = body.map(|b| b.to_string());
    let r = crate::http::request(
        method,
        &format!("http://{api}/launcher/v1{path}"),
        &[("Content-Type", "application/json")],
        body.as_deref().map(str::as_bytes),
        Duration::from_secs(30),
    )
    .map_err(|e| {
        anyhow::anyhow!("the Vesper Launcher service doesn't answer at {api} ({e}): is it running? (systemctl status vesper-launcher)")
    })?;
    let v: serde_json::Value = serde_json::from_slice(&r.body).unwrap_or_default();
    if !(200..300).contains(&r.status) {
        let m = v["error"]["message"]
            .as_str()
            .map(str::to_string)
            .unwrap_or_else(|| String::from_utf8_lossy(&r.body).trim().to_string());
        anyhow::bail!("{m}");
    }
    Ok(v)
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
            "This machine is in the site already ({}). To join another, leave it first: curl -X DELETE -H 'Content-Type: application/json' http://{}/launcher/v1/setup/join",
            state["join"]["serverName"].as_str().unwrap_or_default(),
            a.api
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
                        "Waiting for an admin to approve \"Vesper Launcher – {}\" in Oriel ▸ Site ▸ Pairings at {}…",
                        v["machineName"].as_str().unwrap_or_default(),
                        j["serverName"].as_str().unwrap_or_default()
                    )?;
                    said = true;
                }
                if !a.wait {
                    writeln!(
                        out,
                        "(Not waiting: see where it stands with curl http://{}/launcher/v1/setup)",
                        a.api
                    )?;
                    return Ok(());
                }
                anyhow::ensure!(
                    Instant::now() < deadline,
                    "no answer from the site yet; it is still waiting (cancel with curl -X DELETE -H 'Content-Type: application/json' http://{}/launcher/v1/setup/join)",
                    a.api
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
        "  - later, the admin pages in a web browser: http://{host}:{port}/admin"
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
