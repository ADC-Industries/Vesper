//! A minimal blocking HTTP/1.0 client for the LAN: health checks, the site's REST API and its
//! update channel (plain `http://`, like the rest of the site's API). HTTP/1.0 keeps the
//! answers simple: no chunked bodies, the connection closes after each one.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::path::Path;
use std::time::Duration;

/// An answer.
pub struct Response {
    /// Its status code.
    pub status: u16,
    /// Its body.
    pub body: Vec<u8>,
}

struct Target {
    host: String,
    port: u16,
    path: String,
}

fn parse_url(url: &str) -> anyhow::Result<Target> {
    let rest = url
        .strip_prefix("http://")
        .ok_or_else(|| anyhow::anyhow!("only http:// addresses are supported: {url}"))?;
    let (hostport, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    let (host, port) = match hostport.rsplit_once(':') {
        Some((h, p)) if !h.ends_with(']') || h.starts_with('[') => (
            h.to_string(),
            p.parse()
                .map_err(|_| anyhow::anyhow!("bad port in {url}"))?,
        ),
        _ => (hostport.to_string(), 80),
    };
    Ok(Target {
        host,
        port,
        path: path.to_string(),
    })
}

fn connect(t: &Target, timeout: Duration) -> anyhow::Result<TcpStream> {
    let host = t.host.trim_start_matches('[').trim_end_matches(']');
    let addr = (host, t.port)
        .to_socket_addrs()?
        .next()
        .ok_or_else(|| anyhow::anyhow!("{} has no address", t.host))?;
    let s = TcpStream::connect_timeout(&addr, timeout)?;
    s.set_read_timeout(Some(timeout))?;
    s.set_write_timeout(Some(timeout))?;
    Ok(s)
}

fn send(
    s: &mut TcpStream,
    t: &Target,
    method: &str,
    headers: &[(&str, &str)],
    body: Option<&[u8]>,
) -> anyhow::Result<()> {
    let mut head = format!(
        "{method} {} HTTP/1.0\r\nHost: {}:{}\r\nUser-Agent: vesper-client\r\n",
        t.path, t.host, t.port
    );
    for (k, v) in headers {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    if let Some(b) = body {
        head.push_str(&format!("Content-Length: {}\r\n", b.len()));
    }
    head.push_str("\r\n");
    s.write_all(head.as_bytes())?;
    if let Some(b) = body {
        s.write_all(b)?;
    }
    s.flush()?;
    Ok(())
}

/// Reads the status line and headers; the reader is left at the body.
fn read_head(r: &mut BufReader<TcpStream>) -> anyhow::Result<u16> {
    read_head_len(r).map(|(s, _)| s)
}

/// [`read_head`], with the answer's `Content-Length`.
fn read_head_len(r: &mut BufReader<TcpStream>) -> anyhow::Result<(u16, Option<u64>)> {
    let mut line = String::new();
    r.read_line(&mut line)?;
    let status = line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| anyhow::anyhow!("not an HTTP answer"))?;
    let mut len = None;
    loop {
        line.clear();
        if r.read_line(&mut line)? == 0 || line == "\r\n" || line == "\n" {
            return Ok((status, len));
        }
        if let Some((k, v)) = line.split_once(':')
            && k.trim().eq_ignore_ascii_case("content-length")
        {
            len = v.trim().parse().ok();
        }
    }
}

/// Sends a request and reads the whole answer.
pub fn request(
    method: &str,
    url: &str,
    headers: &[(&str, &str)],
    body: Option<&[u8]>,
    timeout: Duration,
) -> anyhow::Result<Response> {
    let t = parse_url(url)?;
    let mut s = connect(&t, timeout)?;
    send(&mut s, &t, method, headers, body)?;
    let mut r = BufReader::new(s);
    let status = read_head(&mut r)?;
    let mut body = Vec::new();
    r.read_to_end(&mut body)?;
    Ok(Response { status, body })
}

/// POSTs the file at `file` as the body (`Content-Type: application/octet-stream`, its
/// `Content-Length`, streamed from disk) and reads the whole answer. `progress` hears the
/// bytes sent so far and the file's size, and stops the upload by answering `false` (the
/// error then says `stopped`). `timeout` is per read and write: an answer that comes only
/// after the server has checked a large file needs a long one.
pub fn upload_file(
    url: &str,
    headers: &[(&str, &str)],
    file: &Path,
    timeout: Duration,
    progress: &mut dyn FnMut(u64, u64) -> bool,
) -> anyhow::Result<Response> {
    let mut f = std::fs::File::open(file)?;
    let size = f.metadata()?.len();
    let t = parse_url(url)?;
    let mut s = connect(&t, timeout)?;
    let mut head = format!(
        "POST {} HTTP/1.0\r\nHost: {}:{}\r\nUser-Agent: vesper-client\r\nContent-Type: application/octet-stream\r\nContent-Length: {size}\r\n",
        t.path, t.host, t.port
    );
    for (k, v) in headers {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    head.push_str("\r\n");
    s.write_all(head.as_bytes())?;
    let mut buf = vec![0u8; 256 * 1024];
    let mut sent = 0u64;
    loop {
        if !progress(sent, size) {
            anyhow::bail!("stopped");
        }
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        // A server that refuses the upload early (no room, no right) answers and closes:
        // its answer is read below.
        if let Err(e) = s.write_all(&buf[..n]) {
            let mut r = BufReader::new(s);
            if let Ok(status) = read_head(&mut r) {
                let mut body = Vec::new();
                let _ = r.read_to_end(&mut body);
                return Ok(Response { status, body });
            }
            return Err(e.into());
        }
        sent += n as u64;
    }
    s.flush()?;
    progress(sent, size);
    let mut r = BufReader::new(s);
    let status = read_head(&mut r)?;
    let mut body = Vec::new();
    r.read_to_end(&mut body)?;
    Ok(Response { status, body })
}

/// Downloads `url` into `dest` (a `200` answer only); its size.
pub fn download(
    url: &str,
    headers: &[(&str, &str)],
    dest: &Path,
    timeout: Duration,
) -> anyhow::Result<u64> {
    let t = parse_url(url)?;
    let mut s = connect(&t, timeout)?;
    send(&mut s, &t, "GET", headers, None)?;
    let mut r = BufReader::new(s);
    let status = read_head(&mut r)?;
    if status != 200 {
        let mut b = Vec::new();
        let _ = r.read_to_end(&mut b);
        anyhow::bail!(
            "{url} answered {status}: {}",
            String::from_utf8_lossy(&b).trim()
        );
    }
    let mut f = std::fs::File::create(dest)?;
    let n = std::io::copy(&mut r, &mut f)?;
    f.sync_all()?;
    Ok(n)
}

/// Downloads `url` into `part`, carrying on from its end when it holds the start of an
/// earlier try (a `Range` request; a server that answers `200` sends it whole again).
/// `progress` hears `(received, total)` as it goes, the bytes already there counted, and stops
/// the download by answering `false`. What arrived is kept whenever it stops (the connection
/// dropped, stopped), so the next try carries on. Its size.
pub fn download_resume(
    url: &str,
    headers: &[(&str, &str)],
    part: &Path,
    timeout: Duration,
    progress: &mut dyn FnMut(u64, Option<u64>) -> bool,
) -> anyhow::Result<u64> {
    let have = std::fs::metadata(part).map_or(0, |m| m.len());
    let t = parse_url(url)?;
    let mut s = connect(&t, timeout)?;
    let range = format!("bytes={have}-");
    let mut all: Vec<(&str, &str)> = headers.to_vec();
    if have > 0 {
        all.push(("Range", &range));
    }
    send(&mut s, &t, "GET", &all, None)?;
    let mut r = BufReader::new(s);
    let (status, len) = read_head_len(&mut r)?;
    let mut at = match status {
        206 if have > 0 => have,
        200 => 0,
        // Asked from the end of a whole file: nothing more to get.
        416 if have > 0 => {
            progress(have, Some(have));
            return Ok(have);
        }
        _ => {
            let mut b = Vec::new();
            let _ = r.read_to_end(&mut b);
            anyhow::bail!(
                "{url} answered {status}: {}",
                String::from_utf8_lossy(&b).trim()
            );
        }
    };
    let total = len.map(|n| n + at);
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(at == 0)
        .append(at > 0)
        .open(part)?;
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        if !progress(at, total) {
            f.sync_all()?;
            anyhow::bail!("stopped");
        }
        let n = match r.read(&mut buf) {
            Ok(n) => n,
            Err(e) => {
                f.sync_all()?;
                anyhow::bail!("the connection dropped after {at} bytes: {e}");
            }
        };
        if n == 0 {
            break;
        }
        f.write_all(&buf[..n])?;
        at += n as u64;
    }
    f.sync_all()?;
    progress(at, total);
    if let Some(t) = total
        && at < t
    {
        anyhow::bail!("the connection dropped after {at} of {t} bytes");
    }
    Ok(at)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls_are_parsed() {
        let t = parse_url("http://192.0.2.10:5555/api/v1/server").unwrap();
        assert_eq!(
            (t.host.as_str(), t.port, t.path.as_str()),
            ("192.0.2.10", 5555, "/api/v1/server")
        );
        let t = parse_url("http://[::1]:80").unwrap();
        assert_eq!(
            (t.host.as_str(), t.port, t.path.as_str()),
            ("[::1]", 80, "/")
        );
        let t = parse_url("http://box.local/x").unwrap();
        assert_eq!((t.host.as_str(), t.port), ("box.local", 80));
        assert!(parse_url("https://x").is_err());
    }
}
