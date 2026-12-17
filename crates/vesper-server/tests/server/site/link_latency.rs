//! Probe (bug run 1): latency directly versus through the site's link (a
//! Launcher-like PC: a hosted IDN Node joined by token, `vesper-link-client`'s proxy, the
//! `vesper.api` link service), on the same server, loopback only. Run with
//! `cargo test -p vesper-server --test server site::link_latency -- --ignored --nocapture`.

use super::*;
use futures_util::StreamExt as _;
use std::sync::atomic::{AtomicBool, Ordering};
use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _, BufReader};
use tokio_tungstenite::tungstenite::Message;
use vesper_link_client::node::LinkNode;
use vesper_link_client::proxy::Proxy;
use vesper_link_client::{lan_first, lan_urls};

const RA: &str = "/api/v1/site/remote-access";

fn n() -> usize {
    std::env::var("H4_N")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(1000)
}

/// Milliseconds: median, p90, p99, max, mean, stdev.
fn stats(name: &str, v: &mut [f64]) {
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let pct = |p: f64| v[((v.len() as f64 - 1.0) * p).round() as usize];
    let mean = v.iter().sum::<f64>() / v.len() as f64;
    let sd = (v.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / v.len() as f64).sqrt();
    eprintln!(
        "H4 {name:<44} n={:<5} median={:>8.3} p90={:>8.3} p99={:>8.3} max={:>8.3} mean={:>8.3} sd={:>7.3} (ms)",
        v.len(),
        pct(0.5),
        pct(0.9),
        pct(0.99),
        v[v.len() - 1],
        mean,
        sd
    );
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

/// One request per connection (as `common::http`): connect, send, read to the end.
async fn rtt_new_conn(addr: SocketAddr, auth: Option<&str>, n: usize) -> Vec<f64> {
    let mut out = Vec::with_capacity(n);
    for i in 0..n + 20 {
        let t = Instant::now();
        let mut s = tokio::net::TcpStream::connect(addr).await.unwrap();
        s.set_nodelay(true).unwrap();
        let mut req =
            format!("GET /api/v1/server HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n");
        if let Some(a) = auth {
            req.push_str(&format!("Authorization: Bearer {a}\r\n"));
        }
        req.push_str("\r\n");
        s.write_all(req.as_bytes()).await.unwrap();
        let mut resp = Vec::new();
        s.read_to_end(&mut resp).await.unwrap();
        assert!(
            resp.starts_with(b"HTTP/1.1 200"),
            "{}",
            String::from_utf8_lossy(&resp)
        );
        if i >= 20 {
            out.push(ms(t.elapsed()));
        }
    }
    out
}

/// Requests on one keep-alive connection.
async fn rtt_keep_alive(addr: SocketAddr, auth: Option<&str>, n: usize) -> Vec<f64> {
    let s = tokio::net::TcpStream::connect(addr).await.unwrap();
    s.set_nodelay(true).unwrap();
    let mut s = BufReader::new(s);
    let mut req = format!("GET /api/v1/server HTTP/1.1\r\nHost: {addr}\r\n");
    if let Some(a) = auth {
        req.push_str(&format!("Authorization: Bearer {a}\r\n"));
    }
    req.push_str("\r\n");
    let mut out = Vec::with_capacity(n);
    for i in 0..n + 20 {
        let t = Instant::now();
        s.get_mut().write_all(req.as_bytes()).await.unwrap();
        let mut len = None;
        let mut chunked = false;
        let mut line = String::new();
        let mut first = true;
        loop {
            line.clear();
            s.read_line(&mut line).await.unwrap();
            if first {
                assert!(line.starts_with("HTTP/1.1 200"), "{line}");
                first = false;
            }
            let l = line.trim_end();
            if l.is_empty() {
                break;
            }
            if let Some((k, v)) = l.split_once(':') {
                if k.eq_ignore_ascii_case("content-length") {
                    len = Some(v.trim().parse::<usize>().unwrap());
                }
                if k.eq_ignore_ascii_case("transfer-encoding") && v.contains("chunked") {
                    chunked = true;
                }
            }
        }
        if let Some(len) = len {
            let mut b = vec![0; len];
            s.read_exact(&mut b).await.unwrap();
        } else {
            assert!(chunked, "a length or chunks");
            loop {
                line.clear();
                s.read_line(&mut line).await.unwrap();
                let n = usize::from_str_radix(line.trim(), 16).unwrap();
                let mut b = vec![0; n + 2];
                s.read_exact(&mut b).await.unwrap();
                if n == 0 {
                    break;
                }
            }
        }
        if i >= 20 {
            out.push(ms(t.elapsed()));
        }
    }
    out
}

type Ws =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

/// Arrival spacing of `frames` binary frames (ms).
async fn spacing(ws: &mut Ws, frames: usize) -> Vec<f64> {
    let mut last = None::<Instant>;
    let mut out = Vec::new();
    while out.len() < frames {
        let m = tokio::time::timeout(Duration::from_secs(10), ws.next())
            .await
            .expect("a frame within 10 s")
            .expect("open")
            .expect("a message");
        if let Message::Binary(_) = m {
            let now = Instant::now();
            if let Some(l) = last {
                out.push(ms(now - l));
            }
            last = Some(now);
        }
    }
    out
}

/// Headphone chunks for `secs`: arrival gaps (ms), lost frames (sequence jumps), the
/// chunk's nominal length (ms).
async fn phones(ws: &mut Ws, secs: f64, busy: Option<&AtomicBool>) -> (Vec<f64>, u64, f64) {
    let until = Instant::now() + Duration::from_secs_f64(secs);
    let mut last = None::<Instant>;
    let mut next_seq = None::<u64>;
    let mut gaps = Vec::new();
    let mut lost = 0;
    let mut nominal = 0.0;
    while match busy {
        Some(b) => b.load(Ordering::SeqCst),
        None => Instant::now() < until,
    } {
        let m = tokio::time::timeout(Duration::from_secs(10), ws.next())
            .await
            .expect("a chunk within 10 s")
            .expect("open")
            .expect("a message");
        if let Message::Binary(b) = m {
            let now = Instant::now();
            let (h, pcm) = protocol::TranseptMonitorHeader::decode(&b).expect("a header");
            let frames = (pcm.len() / (2 * h.channels as usize)) as u64;
            nominal = frames as f64 * 1000.0 / h.rate as f64;
            if let Some(s) = next_seq
                && h.sequence > s
            {
                lost += h.sequence - s;
            }
            next_seq = Some(h.sequence + frames);
            if let Some(l) = last {
                gaps.push(ms(now - l));
            }
            last = Some(now);
        }
    }
    (gaps, lost, nominal)
}

/// A large chunk PUT to a Codex upload, streamed in 1 MiB writes; seconds taken.
async fn big_upload(addr: SocketAddr, auth: Option<&str>, collection: &str, size: usize) -> f64 {
    let body = json!({"collection": collection, "name": "H4 probe.mp4", "size": size});
    let r = call(addr, "POST", "/api/v1/codex/uploads", auth, Some(body)).await;
    let id = ok(&r, 201, "create an upload")["id"]
        .as_str()
        .unwrap()
        .to_string();
    let t = Instant::now();
    let mut s = tokio::net::TcpStream::connect(addr).await.unwrap();
    let mut req = format!(
        "PUT /api/v1/codex/uploads/{id} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\nContent-Type: application/octet-stream\r\nContent-Length: {size}\r\nContent-Range: bytes 0-{}/{size}\r\n",
        size - 1
    );
    if let Some(a) = auth {
        req.push_str(&format!("Authorization: Bearer {a}\r\n"));
    }
    req.push_str("\r\n");
    s.write_all(req.as_bytes()).await.unwrap();
    let mut x: u32 = 0x1234_5678;
    let piece: Vec<u8> = (0..1 << 20)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            x as u8
        })
        .collect();
    let mut sent = 0;
    while sent < size {
        let n = piece.len().min(size - sent);
        s.write_all(&piece[..n]).await.unwrap();
        sent += n;
    }
    let mut resp = Vec::new();
    tokio::time::timeout(Duration::from_secs(600), s.read_to_end(&mut resp))
        .await
        .expect("the upload answers")
        .unwrap();
    let secs = t.elapsed().as_secs_f64();
    assert!(
        resp.starts_with(b"HTTP/1.1 200"),
        "{}",
        String::from_utf8_lossy(&resp[..resp.len().min(400)])
    );
    let _ = call(
        addr,
        "DELETE",
        &format!("/api/v1/codex/uploads/{id}"),
        auth,
        None,
    )
    .await;
    secs
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "latency probe: run by hand"]
async fn link_latency_probe() {
    let fx = fixture("h4-latency");
    let free_tcp = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    let free_udp = std::net::UdpSocket::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    let site = SiteConfig {
        link_http: free_tcp,
        link_quic: free_udp,
        ..SiteConfig::loopback()
    };
    let server = start_with(&fx, true, site).await;
    let addr = server.addr;
    let ra = get_json_auth(addr, RA, None).await;
    let http_port = ra["status"]["httpPort"].as_u64().expect("its port") as u16;
    let machine = "6d6f636b-0000-4000-8000-0000000000e4";
    let r = http(
        addr,
        "POST",
        "/api/v1/pair",
        &[],
        Some(json!({"code": server.pairing_code(), "clientName": "Probe PC", "launcher": machine})),
    )
    .await;
    let got = ok(&r, 200, "a Launcher pairs");
    let token = lan_first(
        got["linkToken"].as_str().unwrap(),
        // QUIC first, as production tokens carry it; the WebSocket URL is the fallback.
        &lan_urls("127.0.0.1", http_port, free_udp.port()),
    )
    .unwrap();
    let oriel = got["appKeys"]
        .as_array()
        .unwrap()
        .iter()
        .find(|k| k["app"] == "oriel")
        .unwrap()["key"]["token"]
        .as_str()
        .unwrap()
        .to_string();
    let state = fx.dir.join("pc-link");
    let node = tokio::task::spawn_blocking(move || {
        let n = LinkNode::start(&state)?;
        n.enrol(&token, Duration::from_secs(30))?;
        Ok::<_, std::io::Error>(n)
    })
    .await
    .unwrap()
    .expect("the PC joins");
    let until = Instant::now() + Duration::from_secs(30);
    while !node.state().connected {
        assert!(Instant::now() < until, "the link is up");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let st = node.state();
    eprintln!("H4 link transport: {:?} via {:?}", st.transport, st.address);
    let proxy = Proxy::start(
        ([127, 0, 0, 1], 0).into(),
        node.opener(),
        Duration::from_secs(10),
    )
    .await
    .unwrap();
    let paddr = proxy.addr();
    let n = n();
    // The class of each stream the proxy opens, as the server sees it.
    let classes = super::link_classes::record_classes(&server).await;
    let mark = || classes.lock().unwrap().len();
    let since = |from: usize, to: usize| classes.lock().unwrap()[from..to].to_vec();
    let mut used: Vec<(String, Vec<idn_link::stream::Class>)> = Vec::new();

    // 1. Request RTT. Direct as the trusted machine; through the link with the PC's Oriel key
    // (the server's auth path differs a little; the same small `GET /api/v1/server`).
    // Interleaved in blocks so drift (the link's warm-up, the machine's load) hits both.
    let (mut dn, mut ln, mut dk, mut lk) = (vec![], vec![], vec![], vec![]);
    for _ in 0..5 {
        dn.extend(rtt_new_conn(addr, Some(&oriel), n / 5).await);
        ln.extend(rtt_new_conn(paddr, Some(&oriel), n / 5).await);
        dk.extend(rtt_keep_alive(addr, Some(&oriel), n / 5).await);
        lk.extend(rtt_keep_alive(paddr, Some(&oriel), n / 5).await);
    }
    stats("RTT direct, new connection each", &mut dn);
    stats("RTT link proxy, new connection each", &mut ln);
    stats("RTT direct, keep-alive", &mut dk);
    stats("RTT link proxy, keep-alive", &mut lk);

    // 2. Meters frame spacing, both sockets at once (the same ticker).
    let r = http(
        addr,
        "PUT",
        "/api/v1/cantor",
        &[],
        Some(json!({"enabled": true})),
    )
    .await;
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
    let frames: usize = std::env::var("H4_FRAMES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(400);
    let (mut md, _) =
        tokio_tungstenite::connect_async(format!("ws://{addr}/api/v1/cantor/meters?token={oriel}"))
            .await
            .expect("meters directly");
    let m = mark();
    let (mut ml, _) = tokio_tungstenite::connect_async(format!(
        "ws://{paddr}/api/v1/cantor/meters?token={oriel}"
    ))
    .await
    .expect("meters through the link");
    used.push(("meters socket".into(), since(m, mark())));
    let (mut a, mut b) = tokio::join!(spacing(&mut md, frames), spacing(&mut ml, frames));
    stats("meters spacing, direct", &mut a);
    stats("meters spacing, link", &mut b);
    drop((md, ml));

    // 3. Headphone chunk gaps: idle, then while a large upload runs on the same path.
    let collection = get_json(addr, "/api/v1/codex").await["collection"]
        .as_str()
        .unwrap()
        .to_string();
    let size: usize = std::env::var("H4_UPLOAD_MIB")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(512)
        << 20;
    for (name, to) in [("direct", addr), ("link", paddr)] {
        let m = mark();
        let (mut ph, _) = tokio_tungstenite::connect_async(format!(
            "ws://{to}/api/v1/cantor/headphones?token={oriel}"
        ))
        .await
        .expect("the headphones socket");
        if to == paddr {
            used.push(("headphones socket".into(), since(m, mark())));
        }
        let (mut idle, lost, nominal) = phones(&mut ph, 5.0, None).await;
        eprintln!(
            "H4 headphones {name}: chunk = {nominal:.2} ms of audio; idle lost frames {lost}"
        );
        stats(&format!("phones gaps idle, {name}"), &mut idle);
        let running = Arc::new(AtomicBool::new(true));
        let m = mark();
        let upload = {
            let o = oriel.clone();
            let c = collection.clone();
            let r = running.clone();
            tokio::spawn(async move {
                let s = big_upload(to, Some(&o), &c, size).await;
                r.store(false, Ordering::SeqCst);
                s
            })
        };
        let (mut busy, lost_busy, _) = phones(&mut ph, 0.0, Some(&*running)).await;
        let secs = upload.await.unwrap();
        if to == paddr {
            used.push(("upload (create, chunk, delete)".into(), since(m, mark())));
        }
        eprintln!(
            "H4 upload {name}: {} MiB in {secs:.2} s = {:.1} MiB/s; phones lost frames during it {lost_busy}",
            size >> 20,
            (size >> 20) as f64 / secs
        );
        stats(&format!("phones gaps during upload, {name}"), &mut busy);
        let over: usize = busy.iter().filter(|g| **g > 3.0 * nominal).count();
        let over50: usize = busy.iter().filter(|g| **g > 50.0).count();
        eprintln!("H4 phones {name}: gaps > 3x chunk: {over}; gaps > 50 ms: {over50}");
    }

    eprintln!("H4 link classes: {used:?}");
    drop(proxy);
    tokio::task::spawn_blocking(move || node.stop())
        .await
        .unwrap()
        .ok();
    server.shutdown().await.unwrap();
}
