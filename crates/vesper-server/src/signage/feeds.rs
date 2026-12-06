//! Data feeds through IDN's `idn-feeds` (a Google Sheet's link or its published CSV, CSV, TSV,
//! JSON, XML or RSS, from an address or a file on the server): Vesper schedules the reads,
//! keeps the last good rows and maps columns to a feed slide's fields.
//!
//! A feed is read from an `http://` or `https://` address (not this machine's own:
//! [`crate::own_address`]; nor any link-local one, whoever's), or from a file in the signage
//! feeds folder `<data>/signage-feeds/` ([`FOLDER`]), named by its name there: never from
//! anywhere else on the server (H02-5). The address is checked as written when the feed is
//! saved ([`crate::own_address::authority`] reads it; one that programs would read
//! differently is refused). Each read goes through IDN's `read_table_with` under an address
//! check ([`read_options`]): every connection, the first and each redirect's, is checked
//! against the addresses of the one name lookup it connects to, so a name can't answer one
//! address to a check and another to the read (DNS rebinding).

use protocol::{SignageFeed, SignageMapping};
use std::collections::BTreeMap;
use std::path::{Component, Path};

/// The folder in the data directory feed files are read from.
pub const FOLDER: &str = "signage-feeds";

/// A row: its values by column name.
pub type Row = BTreeMap<String, String>;

/// Rows kept per feed (and answered).
pub const KEPT_ROWS: usize = 50;

/// The feed's format as IDN names it.
pub fn format(name: &str) -> Result<idn_feeds::Format, String> {
    idn_feeds::Format::from_name(name.trim())
        .ok_or_else(|| format!("unknown format {name:?}: auto, csv, tsv, json or xml"))
}

/// Where a feed's `url` is read from: the address, or the file's full path in `files` (the
/// signage feeds folder); refused when it is neither (see the module docs).
pub fn source(url: &str, files: &Path) -> Result<String, String> {
    let u = url.trim();
    let lower = u.to_ascii_lowercase();
    if let Some(scheme) = ["http://", "https://"]
        .into_iter()
        .find(|s| lower.starts_with(s))
    {
        let rest = &u[scheme.len()..];
        let host = crate::own_address::authority(rest)?.host;
        if host.is_empty() {
            return Err("the address has no host".into());
        }
        // An IPv6 zone (`%eth0`, `%25eth0` as a URL writes it) is no part of the address.
        let link_local = host
            .split_once('%')
            .map_or(host.as_str(), |(h, _)| h)
            .parse::<std::net::IpAddr>()
            .is_ok_and(crate::own_address::link_local);
        if link_local {
            return Err(format!(
                "{host} is a link-local address: a feed is read from a routed address"
            ));
        }
        if crate::own_address::own_host(&host) {
            return Err(format!(
                "{host} is this machine: a feed is read from elsewhere"
            ));
        }
        return Ok(format!("{scheme}{rest}"));
    }
    let outside = || {
        format!(
            "a feed is an http or https address, or a file in the {FOLDER} folder of the \
             server's data directory"
        )
    };
    if lower.contains("://") {
        return Err(outside());
    }
    let p = Path::new(u);
    let rel = if p.is_absolute() {
        let d = files.canonicalize().unwrap_or_else(|_| files.to_path_buf());
        let full = p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
        full.strip_prefix(&d)
            .or_else(|_| p.strip_prefix(files))
            .map_err(|_| outside())?
            .to_path_buf()
    } else {
        p.to_path_buf()
    };
    if rel.as_os_str().is_empty() || rel.components().any(|c| !matches!(c, Component::Normal(_))) {
        return Err(outside());
    }
    let full = files.join(&rel);
    // A link inside the folder that leads out of it is outside too.
    if let (Ok(f), Ok(d)) = (full.canonicalize(), files.canonicalize())
        && !f.starts_with(&d)
    {
        return Err(outside());
    }
    Ok(full.display().to_string())
}

/// An address a feed may connect to: not this machine's (IDN's `not_this_machine`, and
/// [`crate::own_address::own_ip`]) and not link-local, whoever's.
pub(crate) fn may_connect(ip: std::net::IpAddr) -> bool {
    idn_feeds::not_this_machine(ip)
        && !crate::own_address::own_ip(ip)
        && !crate::own_address::link_local(ip)
}

/// How a feed is read: a file only when `from` is one ([`source`] gave its full path), and
/// an address's every connection (redirects included) checked by [`may_connect`].
fn read_options(from: &str) -> idn_feeds::ReadOptions {
    let lower = from.to_ascii_lowercase();
    idn_feeds::ReadOptions {
        files: !(lower.starts_with("http://") || lower.starts_with("https://")),
        web: idn_feeds::Policy::default().allowing(may_connect),
    }
}

/// Reads a feed now (blocking), its file from `files` (the signage feeds folder): its rows
/// (at most [`KEPT_ROWS`]) and columns.
pub fn read(feed: &SignageFeed, files: &Path) -> Result<(Vec<Row>, Vec<String>), String> {
    let f = format(&feed.format)?;
    let from = source(&feed.url, files)?;
    let (mut rows, mut columns) = idn_feeds::read_table_with(&from, f, &read_options(&from))
        .map_err(|e| {
            if e.kind() == std::io::ErrorKind::PermissionDenied {
                format!("the address leads to this machine: a feed is read from elsewhere ({e})")
            } else {
                e.to_string()
            }
        })?;
    rows.truncate(KEPT_ROWS);
    if columns.is_empty() {
        // JSON and XML rows keep name order: the columns are every name seen.
        for r in &rows {
            for k in r.keys() {
                if !columns.contains(k) {
                    columns.push(k.clone());
                }
            }
        }
    }
    Ok((rows, columns))
}

/// One row through the mapping: (when, title, body). A mapping left empty takes the first
/// column for the title.
pub fn mapped(row: &Row, m: &SignageMapping, columns: &[String]) -> (String, String, String) {
    let get = |c: &str| {
        if c.is_empty() {
            String::new()
        } else {
            row.get(c).cloned().unwrap_or_default()
        }
    };
    let mut title = get(&m.title);
    if m.title.is_empty() && m.body.is_empty() {
        title = columns
            .first()
            .and_then(|c| row.get(c))
            .cloned()
            .unwrap_or_default();
    }
    (get(&m.when), title, get(&m.body))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str, name: &str) -> (Vec<Row>, Vec<String>) {
        idn_feeds::parse_table(text, idn_feeds::Format::Auto, name).unwrap()
    }

    #[test]
    fn csv_tsv_json_and_rss_read_as_rows() {
        let (rows, cols) = parse("Date,Event,Room\nSun 9:00,Breakfast,Hall\n", "events.csv");
        assert_eq!(cols, ["Date", "Event", "Room"]);
        assert_eq!(rows[0]["Event"], "Breakfast");
        let (rows, _) = parse("Date\tEvent\nMon\tChoir\n", "x.tsv");
        assert_eq!(rows[0]["Event"], "Choir");
        let (rows, _) = parse(r#"[{"title":"Youth night","when":"Fri"}]"#, "x.json");
        assert_eq!(rows[0]["title"], "Youth night");
        let rss = r#"<?xml version="1.0"?><rss><channel><title>News</title>
            <item><title>Food drive</title><description>Bring cans</description></item>
            <item><title>Picnic</title></item></channel></rss>"#;
        let (rows, _) = parse(rss, "news.rss");
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0]["title"], "Food drive");
    }

    #[test]
    fn columns_map_to_fields() {
        let (rows, cols) = parse("When,What,Notes\nSun,Picnic,Bring a chair\n", "e.csv");
        let m = SignageMapping {
            title: "What".into(),
            body: "Notes".into(),
            when: "When".into(),
        };
        assert_eq!(
            mapped(&rows[0], &m, &cols),
            ("Sun".into(), "Picnic".into(), "Bring a chair".into())
        );
        // Nothing mapped: the first column is the title.
        assert_eq!(mapped(&rows[0], &SignageMapping::default(), &cols).1, "Sun");
    }

    #[test]
    fn a_file_on_the_server_is_read_and_a_missing_one_fails() {
        let dir = std::env::temp_dir().join(format!("vesper-feed-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("events.csv");
        std::fs::write(&p, "Event,When\nPotluck,Sunday\n").unwrap();
        let mut feed = SignageFeed {
            id: "f".into(),
            name: "Events".into(),
            url: "events.csv".into(),
            format: "auto".into(),
            refresh: 60,
            mapping: SignageMapping::default(),
            columns: vec![],
            rows: vec![],
            read_at: None,
            problem: None,
        };
        let (rows, cols) = read(&feed, &dir).unwrap();
        assert_eq!((rows.len(), cols[0].as_str()), (1, "Event"));
        // Its full path in the folder works too.
        feed.url = p.display().to_string();
        assert_eq!(read(&feed, &dir).unwrap().0.len(), 1);
        feed.url = "gone.csv".into();
        assert!(read(&feed, &dir).is_err());
        feed.format = "pdf".into();
        assert!(read(&feed, &dir).unwrap_err().contains("unknown format"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// H02-5: no file outside the signage feeds folder, no address of this machine.
    #[test]
    fn feeds_come_from_their_folder_or_from_elsewhere_on_the_network() {
        let root = std::env::temp_dir().join(format!("vesper-feeds-{}", uuid::Uuid::new_v4()));
        let dir = root.join(FOLDER);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(root.join("secret.json"), "[{\"a\":\"b\"}]").unwrap();
        std::fs::write(dir.join("ok.csv"), "A\n1\n").unwrap();
        let ok = |u: &str| source(u, &dir);
        assert!(ok("ok.csv").is_ok());
        assert!(ok("sub/ok.csv").is_ok(), "a sub-folder is inside");
        for bad in [
            "../secret.json",
            "sub/../../secret.json",
            &root.join("secret.json").display().to_string(),
            "/etc/passwd",
            "file:///etc/passwd",
            "ftp://example.org/a.csv",
            "http://localhost:7788/api/v1/site",
            "http://127.0.0.1/a.csv",
            "https://user@127.0.0.1:80/a.csv",
            "http://[::1]/a.csv",
            "http://169.254.169.254/latest",
            "http://0.0.0.0/",
            "http://127.1/",
            "http://2130706433/",
            "http://LOCALHOST./a",
            "http:///a.csv",
            "http://[fe80::1]/a.csv",
            // Review 8: a zone doesn't hide a link-local address.
            "http://[fe80::2%25eth0]/feed.csv",
            "http://[fe80::2%eth0]/feed.csv",
            "http://[::ffff:169.254.1.2%251]/a.csv",
            "http://u:p/w@127.0.0.1/a.csv",
            "http://example.org\\@127.0.0.1/a.csv",
        ] {
            assert!(ok(bad).is_err(), "{bad} is refused");
        }
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(root.join("secret.json"), dir.join("link.json")).unwrap();
            assert!(ok("link.json").is_err(), "a link out of the folder");
        }
        assert_eq!(
            ok("HTTPS://docs.example.org/x.csv").unwrap(),
            "https://docs.example.org/x.csv"
        );
        let e = ok("http://[fe80::2%25eth0]/feed.csv").unwrap_err();
        assert!(e.contains("link-local"), "{e}");
        assert!(
            ok("http://192.0.2.10:8080/events.json").is_ok(),
            "the LAN is fine"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Review 4: an '@' in the path or query is no host, so such a feed saves; an address
    /// read differently by different programs is refused.
    #[test]
    fn an_at_sign_in_the_path_or_query_is_no_host() {
        let dir = std::env::temp_dir();
        for u in [
            "https://cdn.example.org/@church/events.csv",
            "https://example.org/feed.csv?tag=@",
            "https://example.org/feed.csv?v=a@1",
        ] {
            assert_eq!(source(u, &dir).unwrap(), u);
        }
        let e = source("http://u:p/w@192.0.2.9/a.csv", &dir).unwrap_err();
        assert!(e.contains("% escapes"), "{e}");
    }

    /// Each read connects only where [`may_connect`] lets it, on IDN's one lookup (no second
    /// lookup of ours to differ from: DNS rebinding).
    #[test]
    fn a_read_never_connects_to_this_machine() {
        for own in [
            "127.0.0.1",
            "::1",
            "0.0.0.0",
            "169.254.169.254",
            "::ffff:127.0.0.1",
        ] {
            assert!(!may_connect(own.parse().unwrap()), "{own}");
        }
        assert!(may_connect("192.0.2.10".parse().unwrap()));
        // A listener here, reached by a name that resolves to it: refused at connect time.
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let feed = SignageFeed {
            id: "f".into(),
            name: "Events".into(),
            url: format!("http://localhost:{port}/a.csv"),
            format: "csv".into(),
            refresh: 60,
            mapping: SignageMapping::default(),
            columns: vec![],
            rows: vec![],
            read_at: None,
            problem: None,
        };
        // `source` refuses localhost as written; IDN's check refuses the read itself.
        assert!(read(&feed, &std::env::temp_dir()).is_err());
        let from = format!("http://localhost:{port}/a.csv");
        let e = idn_feeds::read_table_with(&from, idn_feeds::Format::Csv, &read_options(&from))
            .unwrap_err();
        assert_eq!(e.kind(), std::io::ErrorKind::PermissionDenied, "{e}");
        assert!(!read_options(&from).files);
        assert!(read_options("/data/signage-feeds/a.csv").files);
    }
}
