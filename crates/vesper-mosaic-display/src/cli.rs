//! The command line: `vesper-mosaic-display [run]` (the service),
//! `vesper-mosaic-display join CODE` (joins the box's site with the site's code),
//! `vesper-mosaic-display leave` and `vesper-mosaic-display forget NAME` (a remembered site).

use clap::{Parser, Subcommand, ValueEnum};
use std::path::PathBuf;

/// Vesper Mosaic Display: shows the site's sources on this display box's screens.
#[derive(Debug, Parser)]
#[command(name = "vesper-mosaic-display", version)]
pub struct Cli {
    /// The state folder (screens.json, the IDN Node's state, certificates).
    #[arg(long, global = true)]
    pub state: Option<PathBuf>,
    /// What to do (default: run).
    #[command(subcommand)]
    pub command: Option<Command>,
    /// How screens are driven: auto (KMS without a desktop, windows with one), kms, window,
    /// none.
    #[arg(long, value_enum, default_value_t = DisplaysArg::Auto, global = true)]
    pub displays: DisplaysArg,
    /// Whether this program may host the machine's IDN Node: host, client-only.
    #[arg(long, default_value = "host", global = true)]
    pub idn_node: vesper_idn_host::Hosting,
    /// The machine ID (default: the Vesper Launcher's). The Launcher's display box role sets
    /// `VESPER_MACHINE_ID` in the service (a systemd drop-in), since its own state folder,
    /// where its ID file is, isn't readable by the service's user.
    #[arg(long, global = true, env = "VESPER_MACHINE_ID")]
    pub machine_id: Option<String>,
    /// The HTTPS port on the network.
    #[arg(long, default_value_t = protocol::mosaic_box::HTTPS_PORT, global = true)]
    pub https_port: u16,
    /// The plain HTTP port on 127.0.0.1 (health check, read-only).
    #[arg(long, default_value_t = protocol::mosaic_box::LOOPBACK_PORT, global = true)]
    pub loopback_port: u16,
    /// Where `run` logs (default: stderr, the journal under systemd). The last run's log is
    /// kept as `<file>.old`. Windows' logon task has no console: it passes
    /// `%ProgramData%\Vesper Mosaic Display\logs\vesper-mosaic-display.log`.
    #[arg(long, global = true)]
    pub log_file: Option<PathBuf>,
}

/// The subcommands.
#[derive(Debug, Subcommand, PartialEq, Eq)]
pub enum Command {
    /// Runs the box (the service; the default).
    Run,
    /// Joins the site with the code it shows for this machine (six digits). Handed to the
    /// box's running service on its loopback port; with no service answering, it joins here,
    /// hosting the machine's IDN Node with the box's state. Exit codes: 0 joined, 2 bad input
    /// a --site with a port, or several sites found (give --site), 3 can't from here (another program runs the IDN
    /// Node, the service isn't ready yet, or no site found), 4 waiting for an
    /// admin's approval, 5 refused (wrong or expired code, denied, in a site already), 6 no
    /// answer in time, 7 the running service can't join (the machine's IDN Node runs in
    /// another program; trying again won't help), 1 anything else.
    Join {
        /// The join code.
        code: String,
        /// The site's server: its host name or IP address alone (a site's discovery server is
        /// always on port 5959; a port given is refused); default: the box's, else the one
        /// site found on the network.
        #[arg(long)]
        site: Option<String>,
        /// Seconds to wait for the site's answer.
        #[arg(long, default_value_t = 30)]
        wait: u64,
    },
    /// Leaves the box's site (or cancels a join still waiting), with the box's service
    /// stopped. Exit codes as for join.
    Leave,
    /// Forgets a site the box remembers but isn't active in (one that removed the box, or one
    /// it no longer serves), with the box's service stopped: its certificates and settings on
    /// the box are deleted; the site isn't told. Exit codes: 0 forgotten, 2 no remembered site
    /// by that name (or several), 3 can't from here (the box's service runs, or another
    /// program runs the IDN Node), 5 refused (the active site: leave it or switch first), 1
    /// anything else (the Node couldn't forget it).
    Forget {
        /// The site: its name, slot (`site-N`) or id, as the box's diagnostics list them.
        #[arg(value_name = "NAME")]
        site: String,
    },
}

/// `--displays`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum DisplaysArg {
    Auto,
    Kms,
    Window,
    None,
}

impl From<DisplaysArg> for displays::Choice {
    fn from(d: DisplaysArg) -> Self {
        match d {
            DisplaysArg::Auto => displays::Choice::Auto,
            DisplaysArg::Kms => displays::Choice::Kms,
            DisplaysArg::Window => displays::Choice::Window,
            DisplaysArg::None => displays::Choice::None,
        }
    }
}

impl Cli {
    /// The state folder: `--state`, else the platform's.
    pub fn state_dir(&self) -> PathBuf {
        self.state
            .clone()
            .unwrap_or_else(crate::state::default_state_dir)
    }

    /// The options of `run`.
    pub fn run_options(&self) -> crate::RunOptions {
        crate::RunOptions {
            state_dir: self.state_dir(),
            displays: self.displays.into(),
            hosting: self.idn_node,
            machine_id: self.machine_id.clone(),
            https_port: self.https_port,
            loopback_port: self.loopback_port,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Cli {
        Cli::try_parse_from(std::iter::once("vesper-mosaic-display").chain(args.iter().copied()))
            .unwrap()
    }

    #[test]
    fn run_is_the_default() {
        let c = parse(&[]);
        assert_eq!(c.command, None);
        let o = c.run_options();
        assert_eq!(o.https_port, 5557);
        assert_eq!(o.loopback_port, 5558);
        assert_eq!(o.displays, displays::Choice::Auto);
        assert_eq!(o.hosting, vesper_idn_host::Hosting::Host);
        assert_eq!(c.log_file, None);
        assert_eq!(parse(&["run"]).command, Some(Command::Run));
        // The Windows task's command line.
        let c = parse(&[
            "run",
            "--displays",
            "window",
            "--log-file",
            r"C:\ProgramData\Vesper Mosaic Display\logs\vesper-mosaic-display.log",
        ]);
        assert_eq!(c.displays, DisplaysArg::Window);
        assert!(
            c.log_file
                .unwrap()
                .to_string_lossy()
                .ends_with(r"logs\vesper-mosaic-display.log")
        );
    }

    #[test]
    fn options_and_join() {
        let c = parse(&[
            "--state",
            "/tmp/box",
            "--displays",
            "kms",
            "--idn-node",
            "client-only",
            "join",
            "482 913",
        ]);
        assert_eq!(
            c.command,
            Some(Command::Join {
                code: "482 913".into(),
                site: None,
                wait: 30
            })
        );
        assert_eq!(
            parse(&["join", "482913", "--site", "192.0.2.1", "--wait", "5"]).command,
            Some(Command::Join {
                code: "482913".into(),
                site: Some("192.0.2.1".into()),
                wait: 5
            })
        );
        assert_eq!(parse(&["leave"]).command, Some(Command::Leave));
        assert_eq!(
            parse(&["forget", "Old Hall"]).command,
            Some(Command::Forget {
                site: "Old Hall".into()
            })
        );
        assert_eq!(
            parse(&["--state", "/tmp/box", "forget", "site-2"]).command,
            Some(Command::Forget {
                site: "site-2".into()
            })
        );
        assert_eq!(c.state_dir(), PathBuf::from("/tmp/box"));
        assert_eq!(c.displays, DisplaysArg::Kms);
        assert_eq!(c.idn_node, vesper_idn_host::Hosting::ClientOnly);
        // Options after the subcommand too.
        let c = parse(&["run", "--https-port", "6557", "--machine-id", "m-1"]);
        assert_eq!(c.run_options().https_port, 6557);
        assert_eq!(c.run_options().machine_id.as_deref(), Some("m-1"));
    }

    /// The Launcher hands the service its machine ID in the environment.
    #[test]
    fn the_machine_id_comes_from_the_environment_too() {
        use clap::CommandFactory;
        let cmd = Cli::command();
        let a = cmd
            .get_arguments()
            .find(|a| a.get_id() == "machine_id")
            .unwrap();
        assert_eq!(a.get_env(), Some(std::ffi::OsStr::new("VESPER_MACHINE_ID")));
    }

    #[test]
    fn bad_input_is_refused() {
        let bad = |args: &[&str]| {
            Cli::try_parse_from(std::iter::once("x").chain(args.iter().copied())).is_err()
        };
        assert!(bad(&["join"]), "join needs a code");
        assert!(bad(&["forget"]), "forget needs a site");
        assert!(bad(&["--displays", "hologram"]));
        assert!(bad(&["--idn-node", "maybe"]));
        assert!(bad(&["dance"]));
    }
}
