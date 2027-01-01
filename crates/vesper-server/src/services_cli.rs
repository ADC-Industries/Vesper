//! `vesper services …`: the server's services ([`crate::services`]) from the command line, on
//! the machine or in its container. It asks the server that runs, over its API, and starts
//! nothing itself.
//!
//! ```text
//! vesper services                      what the server does, how it is, and who uses it
//! vesper services disable cantor       turn one off (refused while it is in use: --force)
//! vesper services enable cantor
//! vesper services restart screens
//! ```

use clap::{Parser, Subcommand};
use protocol::{
    ApiError, ErrorCode, ErrorResponse, RestartService, ServerServices, ServiceId, ServiceState,
    SetService,
};
use std::ffi::OsString;
use std::io::Write;
use std::process::ExitCode;
use std::time::Duration;

/// How long the server may take (a recording is finished first; it answers within half a
/// minute, however long that takes).
const LIMIT: Duration = Duration::from_secs(60);

/// What this Vesper server does, and turning it on or off.
#[derive(Parser, Debug)]
#[command(name = "vesper services", bin_name = "vesper services")]
struct Services {
    #[command(subcommand)]
    what: Option<What>,
    /// Do it although it is in use (a recording is finished and saved first).
    #[arg(long, global = true)]
    force: bool,
    /// Print the server's answer as JSON.
    #[arg(long, global = true)]
    json: bool,
    /// The server's address, when it doesn't listen on this machine's port 5555.
    #[arg(
        long,
        global = true,
        value_name = "ADDRESS",
        default_value = "127.0.0.1:5555"
    )]
    server: String,
}

#[derive(Subcommand, Debug)]
enum What {
    /// Turn a service on: screens, cantor, transept or codex.
    Enable { name: ServiceId },
    /// Turn a service off. Its settings and files stay.
    Disable { name: ServiceId },
    /// Stop a service and start it again: screens, cantor, transept or core.
    Restart { name: ServiceId },
}

/// Does `vesper services …` when that is what was asked (`None`: it wasn't).
pub fn run_if_asked() -> Option<ExitCode> {
    let args: Vec<OsString> = std::env::args_os().collect();
    if args.get(1).is_none_or(|a| a != "services") {
        return None;
    }
    let a = match Services::try_parse_from(&args[1..]) {
        Ok(a) => a,
        Err(e) => {
            let _ = e.print();
            return Some(ExitCode::from(e.exit_code() as u8));
        }
    };
    let (mut out, mut err) = (std::io::stdout(), std::io::stderr());
    // (Nobody reads on: nothing to say it to.)
    Some(run(&a, &mut out, &mut err).unwrap_or(ExitCode::FAILURE))
}

fn run(a: &Services, out: &mut impl Write, err: &mut impl Write) -> std::io::Result<ExitCode> {
    let r = match ask(a) {
        Ok(r) => r,
        Err(e) => {
            if a.json {
                let e = serde_json::json!({ "error": e });
                writeln!(out, "{}", serde_json::to_string_pretty(&e)?)?;
            }
            refused(a, &e, err)?;
            return Ok(ExitCode::FAILURE);
        }
    };
    if a.json {
        writeln!(out, "{}", serde_json::to_string_pretty(&r)?)?;
    } else {
        write!(out, "{}", said(a, &r))?;
    }
    Ok(ExitCode::SUCCESS)
}

/// Why it wasn't done.
fn refused(a: &Services, e: &ApiError, err: &mut impl Write) -> std::io::Result<()> {
    let (Some(live), Some(What::Disable { name } | What::Restart { name })) = (&e.live, &a.what)
    else {
        return writeln!(err, "Error: {}", e.message);
    };
    writeln!(err, "{name} is in use:", name = name.as_str())?;
    for l in live.iter() {
        writeln!(err, "  {l}")?;
    }
    writeln!(err, "Add --force to do it all the same.")
}

/// The server's base address of `given`: `host`, `host:port` or a URL.
fn base(given: &str) -> String {
    let given = given.trim().trim_end_matches('/');
    if given.starts_with("http://") || given.starts_with("https://") {
        return given.to_owned();
    }
    let (host, port) = match given.rsplit_once(':') {
        Some((h, p)) if p.parse::<u16>().is_ok() && (!h.contains(':') || h.ends_with(']')) => {
            (h, p.to_owned())
        }
        _ => (given, protocol::DEFAULT_PORT.to_string()),
    };
    if host.contains(':') && !host.starts_with('[') {
        return format!("http://[{host}]:{port}");
    }
    format!("http://{host}:{port}")
}

fn ask(a: &Services) -> Result<ServerServices, ApiError> {
    let json = |v: Result<Vec<u8>, serde_json::Error>| v.unwrap_or_default();
    let confirm = a.force;
    let set = |enabled| {
        let b = SetService {
            enabled,
            confirm,
            password: None,
        };
        json(serde_json::to_vec(&b))
    };
    let (method, path, body) = match &a.what {
        None => ("GET", String::new(), None),
        Some(What::Enable { name }) => ("PUT", format!("/{}", name.as_str()), Some(set(true))),
        Some(What::Disable { name }) => ("PUT", format!("/{}", name.as_str()), Some(set(false))),
        Some(What::Restart { name }) => {
            let b = RestartService {
                confirm,
                password: None,
            };
            let path = format!("/{}/restart", name.as_str());
            ("POST", path, Some(json(serde_json::to_vec(&b))))
        }
    };
    let base = base(&a.server);
    let url = format!("{base}{}/server/services{path}", protocol::API_PREFIX);
    let headers: &[(&str, &str)] = if body.is_some() {
        &[("Content-Type", "application/json")]
    } else {
        &[]
    };
    let r = vesper_launcher::http::request(method, &url, headers, body.as_deref(), LIMIT);
    let r = r.map_err(|e| {
        ApiError::new(
            ErrorCode::Unavailable,
            format!("the Vesper server at {base} doesn't answer: is it running? ({e})"),
        )
    })?;
    if (200..300).contains(&r.status) {
        return serde_json::from_slice(&r.body).map_err(|e| {
            ApiError::new(
                ErrorCode::Internal,
                format!("what answers at {base} isn't a Vesper server of this version ({e})"),
            )
        });
    }
    if r.status == 401 {
        return Err(ApiError::new(
            ErrorCode::Unauthorized,
            format!(
                "{base} answers only paired apps: run this on the server itself, or use Vesper Site Manager"
            ),
        ));
    }
    Err(
        serde_json::from_slice::<ErrorResponse>(&r.body).map_or_else(
            |_| ApiError::new(ErrorCode::Internal, format!("{base} answered {}", r.status)),
            |e| e.error,
        ),
    )
}

fn state(s: ServiceState) -> &'static str {
    match s {
        ServiceState::Off => "off",
        ServiceState::Starting => "starting",
        ServiceState::Running => "running",
        ServiceState::Stopping => "stopping",
        ServiceState::Down => "down",
    }
}

fn said(a: &Services, r: &ServerServices) -> String {
    let one = match &a.what {
        None => None,
        Some(What::Enable { name } | What::Disable { name } | What::Restart { name }) => {
            Some(*name)
        }
    };
    if one == Some(ServiceId::Core) {
        return "Core is being restarted.\n".into();
    }
    let mut text = String::new();
    for s in r.services.iter().filter(|s| one.is_none_or(|o| o == s.id)) {
        let name = s.id.as_str();
        let why = s
            .problem
            .as_ref()
            .map_or(String::new(), |p| format!("  {p}"));
        text.push_str(&format!("{name:<10}{:<10}{why}", state(s.state)));
        text.truncate(text.trim_end().len());
        text.push('\n');
        if one.is_none() {
            for u in &s.uses {
                text.push_str(&format!("{:<20}{}\n", "", u.text));
            }
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use protocol::{ServiceStatus, ServiceUse, ServiceUseKind};

    fn parse(args: &[&str]) -> Result<Services, clap::Error> {
        Services::try_parse_from([&["services"], args].concat())
    }

    #[test]
    fn the_command_line_is_read() {
        let a = parse(&[]).unwrap();
        assert!(a.what.is_none() && !a.force && !a.json);
        let a = parse(&["disable", "cantor", "--force", "--json"]).unwrap();
        assert!(a.force && a.json);
        assert!(matches!(
            a.what,
            Some(What::Disable {
                name: ServiceId::Cantor
            })
        ));
        let e = parse(&["enable", "desk"]).unwrap_err().to_string();
        assert!(e.contains("expected `screens`"), "{e}");
        let a = parse(&["--server", "hall:6000", "restart", "core"]).unwrap();
        assert_eq!(a.server, "hall:6000");
    }

    #[test]
    fn an_address_is_taken_as_people_write_it() {
        for (given, is) in [
            ("127.0.0.1:5555", "http://127.0.0.1:5555"),
            ("hall", "http://hall:5555"),
            ("http://hall:80/", "http://hall:80"),
            ("[::1]:6000", "http://[::1]:6000"),
            ("::1", "http://[::1]:5555"),
        ] {
            assert_eq!(base(given), is);
        }
    }

    #[test]
    fn what_uses_a_service_is_listed_and_a_refusal_says_what_to_do() {
        let cantor = ServiceStatus {
            id: ServiceId::Cantor,
            name: "Cantor".into(),
            about: String::new(),
            enabled: true,
            state: ServiceState::Running,
            locked: None,
            problem: None,
            uses: vec![ServiceUse {
                kind: ServiceUseKind::App,
                text: "Cantor | Live on Sound PC".into(),
            }],
            off_means: String::new(),
            restarts: 0,
        };
        let r = ServerServices {
            server: "Hall".into(),
            reachable: true,
            at: String::new(),
            services: vec![cantor],
        };
        let text = said(&parse(&[]).unwrap(), &r);
        assert_eq!(
            text,
            "cantor    running\n                    Cantor | Live on Sound PC\n"
        );
        let e = ApiError {
            live: Some(Box::new(vec!["Recording “Sunday”".into()])),
            ..ApiError::new(ErrorCode::LiveShow, "in use")
        };
        let mut err = Vec::new();
        refused(&parse(&["disable", "cantor"]).unwrap(), &e, &mut err).unwrap();
        let text = String::from_utf8(err).unwrap();
        assert!(
            text.contains("Recording “Sunday”") && text.contains("--force"),
            "{text}"
        );
    }
}
