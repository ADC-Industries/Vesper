//! The class of a PC's link streams (`vesper_link_client::class`): through a Launcher-like PC's
//! proxy, Cantor's headphones socket is opened realtime (seen where the server takes it, the
//! `vesper.api` link service's handler); on one kept connection an API call goes normal, an
//! upload's chunk bulk, the next call normal again, on one stream moved between classes.
//!
//! Synthetic names only; loopback only.

use super::*;
use futures_util::StreamExt as _;
use idn_link::stream::Class;
use std::pin::Pin;
use std::sync::Mutex;
use std::task::{Context, Poll};
use tokio::io::{
    AsyncBufReadExt as _, AsyncRead, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _, BufReader,
    ReadBuf,
};
use tokio_tungstenite::tungstenite::Message;
use vesper_link_client::node::LinkNode;
use vesper_link_client::proxy::{Duplex, Opener, Opening, Proxy};
use vesper_link_client::{lan_first, lan_urls};

const RA: &str = "/api/v1/site/remote-access";

/// The class of each stream PCs open to the server's Vesper API from now on, in order, as the
/// server's side sees it (the opener's class in the stream's item; normal when not given).
pub(super) async fn record_classes(server: &RunningServer) -> Arc<Mutex<Vec<Class>>> {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let site = server.shared.site.clone();
    let s = seen.clone();
    tokio::task::spawn_blocking(move || {
        let inner = site
            .link_api()
            .expect("the server serves its API over the link");
        site.set_link_api(Arc::new(
            move |inc: idn_site_manager::link::server::StreamIncoming| {
                let c = idn_link::stream::class_in(&inc.payload).unwrap_or(Class::Normal);
                s.lock().unwrap().push(c);
                inner(inc)
            },
        ));
    })
    .await
    .unwrap();
    seen
}

/// Waits up to 10 s for `n` streams recorded; the last one's class.
async fn nth(seen: &Mutex<Vec<Class>>, n: usize, what: &str) -> Class {
    let until = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(c) = seen.lock().unwrap().get(n - 1) {
            return *c;
        }
        assert!(Instant::now() < until, "no stream for {what}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// A link stream noting each class the proxy moves it to.
struct Noting(Box<dyn Duplex>, Arc<Mutex<Vec<Class>>>);

impl AsyncRead for Noting {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.0).poll_read(cx, buf)
    }
}

impl AsyncWrite for Noting {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        Pin::new(&mut self.0).poll_write(cx, buf)
    }
    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.0).poll_flush(cx)
    }
    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.0).poll_shutdown(cx)
    }
}

impl Duplex for Noting {
    fn set_class(&self, class: Class) {
        self.1.lock().unwrap().push(class);
        self.0.set_class(class);
    }
}

/// One answer on a kept connection: its status and body.
async fn answer(s: &mut BufReader<tokio::net::TcpStream>) -> (u16, Vec<u8>) {
    let mut line = String::new();
    s.read_line(&mut line).await.unwrap();
    let status = line
        .split(' ')
        .nth(1)
        .and_then(|c| c.parse().ok())
        .unwrap_or(0);
    let (mut len, mut chunked) = (None, false);
    loop {
        line.clear();
        s.read_line(&mut line).await.unwrap();
        let l = line.trim_end();
        if l.is_empty() {
            break;
        }
        if let Some((k, v)) = l.split_once(':') {
            if k.eq_ignore_ascii_case("content-length") {
                len = v.trim().parse::<usize>().ok();
            }
            if k.eq_ignore_ascii_case("transfer-encoding") && v.contains("chunked") {
                chunked = true;
            }
        }
    }
    let mut body = Vec::new();
    if chunked {
        loop {
            line.clear();
            s.read_line(&mut line).await.unwrap();
            let n = usize::from_str_radix(line.trim(), 16).unwrap();
            let mut b = vec![0; n + 2];
            s.read_exact(&mut b).await.unwrap();
            body.extend_from_slice(&b[..n]);
            if n == 0 {
                break;
            }
        }
    } else {
        body.resize(len.unwrap_or(0), 0);
        s.read_exact(&mut body).await.unwrap();
    }
    (status, body)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_proxy_opens_live_sockets_realtime_and_uploads_bulk() {
    let fx = fixture("link-classes");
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
    let r = http(
        addr,
        "POST",
        "/api/v1/pair",
        &[],
        Some(json!({
            "code": server.pairing_code(),
            "clientName": "Classes PC",
            "launcher": "6d6f636b-0000-4000-8000-0000000000c7"
        })),
    )
    .await;
    let got = ok(&r, 200, "a Launcher pairs");
    let token = lan_first(
        got["linkToken"].as_str().unwrap(),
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
    // The PC's opener, noting each class its streams are moved to.
    let moved = Arc::new(Mutex::new(Vec::new()));
    let inner = node.opener();
    let m = moved.clone();
    let opener: Opener = Arc::new(move |class| -> Opening {
        let opening = inner(class);
        let m = m.clone();
        Box::pin(async move { Ok(Box::new(Noting(opening.await?, m)) as Box<dyn Duplex>) })
    });
    let proxy = Proxy::start(([127, 0, 0, 1], 0).into(), opener, Duration::from_secs(10))
        .await
        .unwrap();
    let paddr = proxy.addr();
    let r = http(
        addr,
        "PUT",
        "/api/v1/cantor",
        &[],
        Some(json!({"enabled": true})),
    )
    .await;
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
    let seen = record_classes(&server).await;

    // The headphones: realtime, and the sound comes.
    let (mut ph, _) = tokio_tungstenite::connect_async(format!(
        "ws://{paddr}/api/v1/cantor/headphones?token={oriel}"
    ))
    .await
    .expect("the headphones socket through the proxy");
    assert_eq!(nth(&seen, 1, "the headphones").await, Class::Realtime);
    loop {
        let m = tokio::time::timeout(Duration::from_secs(10), ph.next())
            .await
            .expect("a chunk within 10 s")
            .expect("open")
            .expect("a message");
        if let Message::Binary(_) = m {
            break;
        }
    }

    // One kept connection: a call, an upload's chunk, a call.
    let collection = get_json(addr, "/api/v1/codex").await["collection"]
        .as_str()
        .unwrap()
        .to_string();
    let size = 64 * 1024;
    let body = json!({"collection": collection, "name": "Classes probe.mp4", "size": size});
    let r = call(
        addr,
        "POST",
        "/api/v1/codex/uploads",
        Some(&oriel),
        Some(body),
    )
    .await;
    let id = ok(&r, 201, "create an upload")["id"]
        .as_str()
        .unwrap()
        .to_string();
    let tcp = tokio::net::TcpStream::connect(paddr).await.unwrap();
    tcp.set_nodelay(true).unwrap();
    let mut s = BufReader::new(tcp);
    let get = format!(
        "GET /api/v1/state HTTP/1.1\r\nHost: {paddr}\r\nAuthorization: Bearer {oriel}\r\n\r\n"
    );
    s.get_mut().write_all(get.as_bytes()).await.unwrap();
    assert_eq!(answer(&mut s).await.0, 200, "a call");
    assert_eq!(nth(&seen, 2, "the kept connection").await, Class::Normal);
    assert!(moved.lock().unwrap().is_empty(), "{moved:?}");
    let put = format!(
        "PUT /api/v1/codex/uploads/{id} HTTP/1.1\r\nHost: {paddr}\r\nContent-Type: application/octet-stream\r\nContent-Length: {size}\r\nContent-Range: bytes 0-{}/{size}\r\nAuthorization: Bearer {oriel}\r\n\r\n",
        size - 1
    );
    s.get_mut().write_all(put.as_bytes()).await.unwrap();
    s.get_mut().write_all(&vec![0x5a; size]).await.unwrap();
    let (status, body) = answer(&mut s).await;
    assert_eq!(status, 200, "{}", String::from_utf8_lossy(&body));
    assert_eq!(*moved.lock().unwrap(), [Class::Bulk], "the chunk in bulk");
    s.get_mut().write_all(get.as_bytes()).await.unwrap();
    assert_eq!(answer(&mut s).await.0, 200, "a call again");
    assert_eq!(
        *moved.lock().unwrap(),
        [Class::Bulk, Class::Normal],
        "the next call normal again"
    );
    assert_eq!(
        seen.lock().unwrap().len(),
        2,
        "one stream for the headphones, one for the kept connection"
    );
    drop(s);

    drop((ph, proxy));
    tokio::task::spawn_blocking(move || node.stop())
        .await
        .unwrap()
        .ok();
    server.shutdown().await.unwrap();
}
