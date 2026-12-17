//! The Codex's requests over a link stream (`docs/REMOTE-ACCESS-PLAN.md`, L3b): the link
//! service [`protocol::LINK_CODEX_SERVICE`], served by the site's server in-process (machines
//! tagged [`protocol::LINK_MACHINE_TAG`]) and by a machine's Node where a Vesper server is a
//! machine of the site (the site's pushes to it, and another box showing its own Codex through
//! it). The request kinds and their JSON are the `channel/1` ones ([`super::link`]); only the
//! carrier differs, so one handler ([`super::link::CodexHandler`], the mirror's) answers both.
//!
//! **One request per stream**, in frames (a frame: its length as a big-endian `u32`, then its
//! bytes, at most [`MAX_FRAME`]):
//!
//! | Who | Frames |
//! |---|---|
//! | opener | [`Head`] `{v, kind}`, then the request's payload |
//! | server | [`Answer`] `{v, reply, error?}` (`reply`: `ok`, `error`, `unknown`, `refused`), then the answer's payload (empty unless `ok`); then the stream ends |
//!
//! A frame over [`MAX_FRAME`] is refused (the channel's payload limit, so a request means the
//! same on both carriers; anything larger goes in pieces, as the Codex's media does).

use idn_open_protocol::channel::{Handler, Peer, Reply};
use serde::{Deserialize, Serialize};
use std::io;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

/// The [`Peer::kind`] of a machine a request came from over the link (a device certificate's
/// kinds are `output`, `input` and `app`, so a channel peer is never one): the link has
/// checked it is a machine of the site, enrolled and tagged for the service.
pub const LINK_PEER_KIND: &str = "link";
/// The largest frame (16 MiB: `channel/1`'s payload limit, and IDN's largest stored item).
pub const MAX_FRAME: usize = 16 << 20;
/// The framing's version (`v`).
pub const VERSION: u32 = 1;
/// How long the server waits for a request's frames once the stream is open.
pub const READ_TIMEOUT: Duration = Duration::from_secs(30);

/// A request's head.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Head {
    /// [`VERSION`].
    pub v: u32,
    /// The request's kind (`vesper.codex.hello`, …).
    pub kind: String,
}

/// An answer's head.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Answer {
    /// [`VERSION`].
    pub v: u32,
    /// `ok`, `error`, `unknown` or `refused` (as [`Reply`]).
    pub reply: String,
    /// Why, for `error`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

fn bad(msg: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg.into())
}

/// Writes one frame.
pub async fn write_frame<W: AsyncWrite + Unpin>(w: &mut W, bytes: &[u8]) -> io::Result<()> {
    if bytes.len() > MAX_FRAME {
        return Err(bad(format!(
            "a frame of {} bytes (at most {MAX_FRAME})",
            bytes.len()
        )));
    }
    w.write_all(&(bytes.len() as u32).to_be_bytes()).await?;
    w.write_all(bytes).await?;
    Ok(())
}

/// Reads one frame (`UnexpectedEof` when the stream ended before it).
pub async fn read_frame<R: AsyncRead + Unpin>(r: &mut R) -> io::Result<Vec<u8>> {
    let mut len = [0u8; 4];
    r.read_exact(&mut len).await?;
    let len = u32::from_be_bytes(len) as usize;
    if len > MAX_FRAME {
        return Err(bad(format!("a frame of {len} bytes (at most {MAX_FRAME})")));
    }
    let mut buf = vec![0u8; len];
    r.read_exact(&mut buf).await?;
    Ok(buf)
}

/// Sends request `kind` with `payload` on a freshly opened stream and reads its answer.
pub async fn ask<S: AsyncRead + AsyncWrite + Unpin>(
    s: &mut S,
    kind: &str,
    payload: &[u8],
) -> io::Result<Reply> {
    let head = serde_json::to_vec(&Head {
        v: VERSION,
        kind: kind.to_string(),
    })
    .map_err(|e| bad(e.to_string()))?;
    write_frame(s, &head).await?;
    write_frame(s, payload).await?;
    s.flush().await?;
    let answer: Answer = serde_json::from_slice(&read_frame(s).await?)
        .map_err(|e| bad(format!("an unreadable answer: {e}")))?;
    let body = read_frame(s).await?;
    Ok(match answer.reply.as_str() {
        "ok" => Reply::Ok(body),
        "error" => Reply::Error(answer.error.unwrap_or_default()),
        "refused" => Reply::Refused,
        _ => Reply::Unknown,
    })
}

/// A stream to a link service, both ways (a hosted Node's link stream, a test's pipe).
pub trait LinkDuplex: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> LinkDuplex for T {}

/// A stream being opened to the site's [`protocol::LINK_CODEX_SERVICE`] over this machine's
/// link ([`crate::Server::open_codex_stream`]).
pub type LinkOpening =
    std::pin::Pin<Box<dyn std::future::Future<Output = io::Result<Box<dyn LinkDuplex>>> + Send>>;

/// What opens streams to the site's Codex over the link; `bulk`: sent behind everything else
/// on the link (documents, packages), else as a normal call.
pub type LinkStreams = Arc<dyn Fn(bool) -> LinkOpening + Send + Sync>;

/// The request kinds sent in bulk over the link (documents, packages, media pieces); the rest
/// are small. Every kind is listed with its class in this module's tests, so a new one can't be
/// left out unnoticed.
pub const BULK_KINDS: &[&str] = &[
    super::link::DOCS,
    super::link::INDEX,
    super::backups::remote::BACKUP_OFFER,
    super::backups::remote::RESTORE_BEGIN,
    super::adopt::ADOPT_DOCS,
    super::adopt::UPLOAD_CHUNK,
    super::sync_run::SYNC_APPLY,
    super::sync_run::SYNC_MEDIA,
];

/// One request to the site's Codex over the link (blocking): a stream from `open` (in bulk for
/// [`BULK_KINDS`]), the request, its answer, all within `timeout`, run on `rt` from a thread of
/// its own (so it works from a plain thread and from a runtime's blocking thread alike).
pub fn request_over(
    open: &LinkStreams,
    rt: &tokio::runtime::Handle,
    kind: &str,
    payload: &[u8],
    timeout: Duration,
) -> io::Result<Reply> {
    let bulk = BULK_KINDS.contains(&kind);
    let fut = {
        let open = open.clone();
        let (kind, payload) = (kind.to_string(), payload.to_vec());
        async move {
            let exchange = async {
                let mut s = open(bulk).await?;
                ask(&mut s, &kind, &payload).await
            };
            tokio::time::timeout(timeout, exchange)
                .await
                .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "no answer in time"))?
        }
    };
    std::thread::scope(|sc| {
        sc.spawn(|| rt.block_on(fut))
            .join()
            .unwrap_or_else(|_| Err(io::Error::other("the link's request panicked")))
    })
}

/// The answer's head and payload for `reply`.
fn answer_of(reply: Reply) -> (Answer, Vec<u8>) {
    let head = |reply: &str, error: Option<String>| Answer {
        v: VERSION,
        reply: reply.to_string(),
        error,
    };
    match reply {
        Reply::Ok(b) => (head("ok", None), b),
        Reply::Error(e) => (head("error", Some(e)), Vec::new()),
        Reply::Refused => (head("refused", None), Vec::new()),
        Reply::Unknown => (head("unknown", None), Vec::new()),
    }
}

/// Answers the one request on stream `s` from `from` with `handler` (its `on_request`, run on
/// a blocking thread of `rt`: the Codex's answers read files and wait for its writer), then
/// ends the stream. A stream that sends no request within [`READ_TIMEOUT`] is dropped.
pub async fn serve<S>(
    mut s: S,
    from: Peer,
    handler: Arc<dyn Handler>,
    rt: tokio::runtime::Handle,
) -> io::Result<()>
where
    S: AsyncRead + AsyncWrite + Unpin + Send,
{
    let read = async {
        let head = read_frame(&mut s).await?;
        let payload = read_frame(&mut s).await?;
        Ok::<_, io::Error>((head, payload))
    };
    let (head, payload) = tokio::time::timeout(READ_TIMEOUT, read)
        .await
        .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "no request on the stream"))??;
    let reply = match serde_json::from_slice::<Head>(&head) {
        Ok(h) if h.v == VERSION => {
            let kind = h.kind;
            rt.spawn_blocking(move || handler.on_request(&from, &kind, payload))
                .await
                .unwrap_or_else(|e| Reply::Error(format!("the request failed: {e}")))
        }
        Ok(h) => Reply::Error(format!(
            "the Codex's link stream version {} (this server reads {VERSION})",
            h.v
        )),
        Err(e) => Reply::Error(format!("bad request: {e}")),
    };
    let (answer, body) = answer_of(reply);
    let answer = serde_json::to_vec(&answer).map_err(|e| bad(e.to_string()))?;
    write_frame(&mut s, &answer).await?;
    write_frame(&mut s, &body).await?;
    s.flush().await?;
    s.shutdown().await
}

/// The site's server's handler for [`protocol::LINK_CODEX_SERVICE`] streams (served
/// in-process, `vesper_site::Site::set_link_service`): each stream answered by this server's
/// Codex ([`super::link::CodexHandler`], as on its channel), from the machine whose link it
/// came over (its fingerprint and name, as the link authenticated them), on `rt`.
pub fn site_service(
    sh: &Arc<crate::Shared>,
    rt: tokio::runtime::Handle,
) -> idn_site_manager::link::server::StreamHandler {
    let handler: Arc<dyn Handler> = Arc::new(super::link::CodexHandler::new(sh, sh.codex_link()));
    let site = Arc::downgrade(sh.site());
    Arc::new(move |inc: idn_site_manager::link::server::StreamIncoming| {
        let handler = handler.clone();
        let on = rt.clone();
        let site = site.clone();
        rt.spawn(async move {
            let machine = inc.machine.clone();
            let device = tokio::task::spawn_blocking(move || {
                site.upgrade().and_then(|s| device_of(&s, &machine))
            })
            .await
            .ok()
            .flatten();
            let from = Peer {
                fingerprint: device.unwrap_or(inc.machine),
                name: inc.name,
                kind: LINK_PEER_KIND.into(),
            };
            let machine = from.fingerprint.clone();
            if let Err(e) = serve(Box::pin(inc.stream), from, handler, on).await {
                tracing::debug!(%machine, "the Codex over the link: {e}");
            }
        });
    })
}

/// The device of the site link machine `machine` stands for, by the tags the site's server
/// gave it: the Vesper box whose word enrolled it ([`vesper_site::remote::LINK_BOX_TAG`]: the
/// box's Node, so its requests are the box's), else the device it was enrolled for
/// ([`protocol::LINK_MACHINE_TAG`]). `None`: neither (its own fingerprint stands). Blocking.
pub fn device_of(site: &vesper_site::Site, machine: &str) -> Option<String> {
    let h = site.handle()?;
    let link = h.link()?;
    let machines = link.machines().ok()?;
    let m = machines
        .iter()
        .find(|m| m.fingerprint == machine && !m.revoked && !m.left)?;
    device_by_tags(&m.tags)
}

/// [`device_of`]'s choice from a machine's tags.
pub fn device_by_tags(tags: &std::collections::BTreeMap<String, String>) -> Option<String> {
    tags.get(vesper_site::remote::LINK_BOX_TAG)
        .or_else(|| tags.get(protocol::LINK_MACHINE_TAG))
        .filter(|t| !t.is_empty())
        .cloned()
}

/// Sends request `kind` to the show box `box_fp` over the site's link (the site's server: a
/// push to a box that reaches the site by the link alone): a stream opened by the site's Site
/// Manager to the box's Node ([`super::link_library::machine_of_box`]), its
/// [`protocol::LINK_CODEX_SERVICE`], as a normal call. Blocking.
pub fn push_to_box(
    site: &vesper_site::Site,
    box_fp: &str,
    kind: &str,
    payload: &[u8],
    timeout: Duration,
) -> io::Result<Reply> {
    let h = site
        .handle()
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotConnected, "no Site Manager here"))?;
    let link = h.link().ok_or_else(|| {
        io::Error::new(io::ErrorKind::NotConnected, "the site's link isn't running")
    })?;
    let machine = super::link_library::machine_of_box(link, box_fp).ok_or_else(|| {
        io::Error::new(io::ErrorKind::NotFound, "the box isn't on the site's link")
    })?;
    let fut = async {
        let exchange = async {
            let mut s = Box::pin(
                link.open_stream(
                    &machine,
                    protocol::LINK_CODEX_SERVICE,
                    idn_link::stream::Class::Normal,
                )
                .await?,
            );
            ask(&mut s, kind, payload).await
        };
        tokio::time::timeout(timeout, exchange)
            .await
            .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "no answer in time"))?
    };
    std::thread::scope(|sc| {
        sc.spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(fut)
        })
        .join()
        .unwrap_or_else(|_| Err(io::Error::other("the push panicked")))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    /// Answers `echo` with its payload, `fail` with an error, refuses `no`; notes who asked.
    #[derive(Default)]
    struct Echo(Mutex<Vec<(String, String)>>);

    impl Handler for Echo {
        fn on_request(&self, from: &Peer, kind: &str, payload: Vec<u8>) -> Reply {
            self.0
                .lock()
                .unwrap()
                .push((from.fingerprint.clone(), kind.to_string()));
            match kind {
                "echo" => Reply::Ok(payload),
                "fail" => Reply::Error("it failed".into()),
                "no" => Reply::Refused,
                _ => Reply::Unknown,
            }
        }
    }

    fn peer() -> Peer {
        Peer {
            fingerprint: "ab".repeat(32),
            name: "Box".into(),
            kind: "app".into(),
        }
    }

    async fn round(h: Arc<Echo>, kind: &str, payload: &[u8]) -> Reply {
        let (mut a, b) = tokio::io::duplex(1 << 16);
        let rt = tokio::runtime::Handle::current();
        let served = tokio::spawn(serve(b, peer(), h, rt));
        let r = ask(&mut a, kind, payload).await.unwrap();
        served.await.unwrap().unwrap();
        r
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_request_and_its_answer_cross_a_stream() {
        let h = Arc::new(Echo::default());
        let big = vec![7u8; 3 << 20];
        assert_eq!(round(h.clone(), "echo", &big).await, Reply::Ok(big));
        assert_eq!(
            round(h.clone(), "fail", b"{}").await,
            Reply::Error("it failed".into())
        );
        assert_eq!(round(h.clone(), "no", b"").await, Reply::Refused);
        assert_eq!(round(h.clone(), "other", b"").await, Reply::Unknown);
        let seen = h.0.lock().unwrap().clone();
        assert_eq!(seen.len(), 4);
        assert!(
            seen.iter().all(|(fp, _)| fp == &"ab".repeat(32)),
            "who asked"
        );
    }

    #[test]
    fn a_boxs_node_stands_for_the_box() {
        let t = |kv: &[(&str, &str)]| {
            kv.iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect::<std::collections::BTreeMap<_, _>>()
        };
        let node = "aa".repeat(32);
        let vesper = "bb".repeat(32);
        assert_eq!(
            device_by_tags(&t(&[
                (protocol::LINK_MACHINE_TAG, &node),
                (vesper_site::remote::LINK_BOX_TAG, &vesper)
            ])),
            Some(vesper.clone()),
            "enrolled on a box's word: the box"
        );
        assert_eq!(
            device_by_tags(&t(&[(protocol::LINK_MACHINE_TAG, &node)])),
            Some(node),
            "enrolled for a device: the device"
        );
        assert_eq!(device_by_tags(&t(&[(protocol::LINK_PC_TAG, "pc-1")])), None);
    }

    /// Every request kind of the Codex's link and its class over the site's link (bulk: what
    /// carries documents, packages or media; normal: the rest). A kind found in the crate's
    /// source but missing here fails, so a new kind gets a class on purpose.
    #[test]
    fn every_request_kind_has_its_class() {
        use super::super::{adopt, backups::remote, link, sync_run, write_through};
        let classes: &[(&str, bool)] = &[
            (link::HELLO, false),
            (link::CHANGES, false),
            (link::INDEX, true),
            (link::DOCS, true),
            (link::CHANGED, false),
            (link::RESTORE_QUEUED, false),
            (link::FOLLOW_CHANGED, false),
            (link::FETCH_NOW, false),
            (link::PRESENCE, false),
            (link::LOCK, false),
            (link::PRESENCE_CHANGED, false),
            (link::SITE_CODEXES, false),
            (remote::BACKUP_OFFER, true),
            (remote::PENDING_RESTORE, false),
            (remote::RESTORE_BEGIN, true),
            (remote::RESTORE_RESULT, false),
            (write_through::WRITE, false),
            (write_through::SEARCH, false),
            (adopt::ADOPT, false),
            (adopt::ADOPT_DOCS, true),
            (adopt::ADOPT_FINISH, false),
            (adopt::UPLOAD_BEGIN, false),
            (adopt::UPLOAD_CHUNK, true),
            (adopt::UPLOAD_FINISH, false),
            (sync_run::SYNC_APPLY, true),
            (sync_run::SYNC_MEDIA, true),
        ];
        for (kind, bulk) in classes {
            assert_eq!(BULK_KINDS.contains(kind), *bulk, "{kind}");
        }
        for k in BULK_KINDS {
            assert!(classes.iter().any(|(c, _)| c == k), "{k} has no class here");
        }
        // Every `vesper.codex.<kind>` literal in the crate's request modules is listed.
        let sources = [
            include_str!("link.rs"),
            include_str!("adopt.rs"),
            include_str!("backups/remote.rs"),
            include_str!("sync_run.rs"),
            include_str!("write_through.rs"),
            include_str!("site_codexes.rs"),
            include_str!("link_library.rs"),
        ];
        // (Not request kinds: the link hook's name.)
        let not_kinds = [super::super::link_library::HOOK];
        for src in sources {
            for (i, _) in src.match_indices("\"vesper.codex.") {
                let rest = &src[i + 1..];
                let kind: String = rest
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric() || *c == '.' || *c == '_')
                    .collect();
                if kind == "vesper.codex." || not_kinds.contains(&kind.as_str()) {
                    continue;
                }
                assert!(
                    classes.iter().any(|(c, _)| *c == kind),
                    "request kind {kind} has no class in this test (bulk or normal over the link?)"
                );
            }
        }
    }

    #[tokio::test]
    async fn frames_over_the_limit_are_refused() {
        let (mut a, mut b) = tokio::io::duplex(64);
        let too_big = vec![0u8; MAX_FRAME + 1];
        assert!(write_frame(&mut a, &too_big).await.is_err());
        a.write_all(&((MAX_FRAME as u32) + 1).to_be_bytes())
            .await
            .unwrap();
        let e = read_frame(&mut b).await.unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::InvalidData);
    }

    #[tokio::test]
    async fn another_version_is_answered_with_an_error() {
        let (mut a, b) = tokio::io::duplex(1 << 12);
        let rt = tokio::runtime::Handle::current();
        let served = tokio::spawn(serve(b, peer(), Arc::new(Echo::default()), rt));
        write_frame(&mut a, br#"{"v":2,"kind":"echo"}"#)
            .await
            .unwrap();
        write_frame(&mut a, b"").await.unwrap();
        let answer: Answer = serde_json::from_slice(&read_frame(&mut a).await.unwrap()).unwrap();
        assert_eq!(answer.reply, "error");
        assert!(answer.error.unwrap().contains("version 2"));
        served.await.unwrap().unwrap();
    }
}
