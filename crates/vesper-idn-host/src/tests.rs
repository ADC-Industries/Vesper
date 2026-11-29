//! The mode decisions over a fake IDN.

use super::*;
use std::cell::RefCell;
use std::sync::atomic::{AtomicUsize, Ordering};

/// A fake machine: what `running_node` answers (in turn), what `start` does per place.
#[derive(Default)]
struct Fake {
    off: bool,
    /// Answers of `running_node`, first to last; the last one repeats.
    running: RefCell<Vec<Option<String>>>,
    /// `start` at the machine's place: Ok, or an error kind (`AddrInUse`: already running).
    machine: Option<io::ErrorKind>,
    user: Option<io::ErrorKind>,
    starts: RefCell<Vec<PlaceKind>>,
}

static STOPS: AtomicUsize = AtomicUsize::new(0);

thread_local! {
    /// What the hosted fake was asked to do, in order (this test's thread).
    static CALLS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

fn called(what: String) {
    CALLS.with(|c| c.borrow_mut().push(what));
}

fn calls() -> Vec<String> {
    CALLS.with(|c| c.borrow().clone())
}

#[derive(Debug)]
struct FakeHandle(PlaceKind);

impl HostedNode for FakeHandle {
    fn endpoint(&self) -> &str {
        match self.0 {
            PlaceKind::Machine => "machine.sock",
            PlaceKind::User => "user.sock",
        }
    }
    fn clock(&self) -> ClockInfo {
        ClockInfo::from_element(&idn_open_protocol::xml::Element::new("clock"))
    }
    fn site_address(&self) -> Option<IpAddr> {
        Some(IpAddr::from([192, 0, 2, 10]))
    }
    fn site_status(&self) -> SiteStatus {
        SiteStatus {
            state: "none".into(),
            ..Default::default()
        }
    }
    fn enrollment(&self) -> Option<Arc<Enrollment>> {
        None
    }
    fn token_check(&self, engine: &str) -> Arc<TokenCheck> {
        called(format!("token_check {engine}"));
        TokenCheck::new(engine, || None)
    }
    fn set_site(&self, server: Option<&str>) -> io::Result<()> {
        called(format!("set_site {server:?}"));
        Ok(())
    }
    fn join_with_code(&self, code: &str) -> Result<(), String> {
        called(format!("join {code}"));
        Ok(())
    }
    fn leave_site(&self) -> Result<(), String> {
        called("leave".into());
        Err("refused: this site locked the machine".into())
    }
    fn sites_found(&self) -> Vec<SiteInfo> {
        vec![SiteInfo {
            name: "site-a".into(),
            addr: std::net::Ipv4Addr::new(192, 0, 2, 1),
            port: 5960,
            ca: "ca".into(),
        }]
    }
    fn search_sites(&self) {
        called("search".into());
    }
    fn stop(self) -> io::Result<()> {
        STOPS.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
}

impl Backend for &Fake {
    type Handle = FakeHandle;
    fn node_off(&self) -> bool {
        self.off
    }
    fn running_node(&self) -> Option<String> {
        let mut r = self.running.borrow_mut();
        if r.len() > 1 {
            r.remove(0)
        } else {
            r.first().cloned().flatten()
        }
    }
    fn start(&self, place: PlaceKind, _state: &Path) -> io::Result<FakeHandle> {
        self.starts.borrow_mut().push(place);
        let fail = match place {
            PlaceKind::Machine => self.machine,
            PlaceKind::User => self.user,
        };
        match fail {
            None => Ok(FakeHandle(place)),
            Some(k) => Err(io::Error::new(k, format!("{place:?} refused"))),
        }
    }
    fn already_running(&self, e: &io::Error) -> bool {
        e.kind() == io::ErrorKind::AddrInUse
    }
}

fn state() -> PathBuf {
    PathBuf::from("data/idn-node")
}

#[test]
fn hosts_at_the_machines_place_when_none_runs() {
    let f = Fake::default();
    let o = decide(&&f, Hosting::Host, &state());
    assert!(
        matches!(o, Outcome::Hosted(FakeHandle(PlaceKind::Machine))),
        "{o:?}"
    );
    assert_eq!(*f.starts.borrow(), [PlaceKind::Machine]);
}

#[test]
fn a_running_node_makes_it_a_client_and_nothing_starts() {
    let f = Fake {
        running: RefCell::new(vec![Some("/run/idn-node/node.sock".into())]),
        ..Default::default()
    };
    for hosting in [Hosting::Host, Hosting::ClientOnly] {
        let o = decide(&&f, hosting, &state());
        assert!(
            matches!(&o, Outcome::Client(ep) if ep == "/run/idn-node/node.sock"),
            "{o:?}"
        );
    }
    assert!(f.starts.borrow().is_empty());
}

#[test]
fn client_only_never_starts_one() {
    let f = Fake::default();
    let o = decide(&&f, Hosting::ClientOnly, &state());
    assert!(
        matches!(&o, Outcome::Unavailable(why) if why.contains("client only")),
        "{o:?}"
    );
    assert!(f.starts.borrow().is_empty());
}

#[test]
fn idn_node_off_means_none() {
    let f = Fake {
        off: true,
        running: RefCell::new(vec![Some("x".into())]),
        ..Default::default()
    };
    let o = decide(&&f, Hosting::Host, &state());
    assert!(
        matches!(&o, Outcome::Unavailable(why) if why.contains("IDN_NODE=off")),
        "{o:?}"
    );
    assert!(f.starts.borrow().is_empty());
}

#[test]
fn a_race_for_the_endpoint_makes_it_the_winners_client() {
    let f = Fake {
        running: RefCell::new(vec![None, Some("winner.sock".into())]),
        machine: Some(io::ErrorKind::AddrInUse),
        ..Default::default()
    };
    let o = decide(&&f, Hosting::Host, &state());
    assert!(
        matches!(&o, Outcome::Client(ep) if ep == "winner.sock"),
        "{o:?}"
    );
    // No second Node at the user's place.
    assert_eq!(*f.starts.borrow(), [PlaceKind::Machine]);
}

#[test]
fn a_taken_endpoint_nobody_answers_on_is_unavailable() {
    let f = Fake {
        machine: Some(io::ErrorKind::AddrInUse),
        ..Default::default()
    };
    let o = decide(&&f, Hosting::Host, &state());
    assert!(
        matches!(&o, Outcome::Unavailable(why) if why.contains("doesn't answer")),
        "{o:?}"
    );
}

#[test]
fn falls_back_to_the_users_place_when_the_machines_is_refused() {
    let f = Fake {
        machine: Some(io::ErrorKind::PermissionDenied),
        ..Default::default()
    };
    let o = decide(&&f, Hosting::Host, &state());
    assert!(
        matches!(o, Outcome::Hosted(FakeHandle(PlaceKind::User))),
        "{o:?}"
    );
    assert_eq!(*f.starts.borrow(), [PlaceKind::Machine, PlaceKind::User]);
}

#[test]
fn both_places_refused_is_unavailable_with_the_first_reason() {
    let f = Fake {
        machine: Some(io::ErrorKind::PermissionDenied),
        user: Some(io::ErrorKind::NotFound),
        ..Default::default()
    };
    let o = decide(&&f, Hosting::Host, &state());
    assert!(
        matches!(&o, Outcome::Unavailable(why) if why.contains("Machine refused")),
        "{o:?}"
    );
}

#[test]
fn machine_node_reports_and_stops_a_hosted_node() {
    let f = Fake::default();
    let n = MachineNode::open_with(&f, Options::new("data"));
    assert_eq!(n.mode(), Mode::Hosted);
    assert_eq!(n.reason(), None);
    assert_eq!(n.endpoint().as_deref(), Some("machine.sock"));
    assert_eq!(n.site_address(), Some(IpAddr::from([192, 0, 2, 10])));
    assert_eq!(n.site_status().map(|s| s.state), Some("none".into()));
    assert!(n.clock().is_some());
    // A hosted Node isn't dropped as a lost client.
    n.client_lost();
    assert_eq!(n.mode(), Mode::Hosted);
    let before = STOPS.load(Ordering::SeqCst);
    n.stop().unwrap();
    assert_eq!(STOPS.load(Ordering::SeqCst), before + 1);
    assert_eq!(n.mode(), Mode::Unavailable);
    assert_eq!(n.reason().as_deref(), Some("stopped"));
    // Stopping again is harmless.
    n.stop().unwrap();
}

#[test]
fn a_client_whose_node_went_hosts_it_here_next_time() {
    let f = Fake {
        running: RefCell::new(vec![Some("installed.sock".into()), None]),
        ..Default::default()
    };
    let n = MachineNode::open_with(&f, Options::new("data"));
    assert_eq!(n.mode(), Mode::Client);
    assert_eq!(n.site_address(), None);
    assert!(n.site_status().is_none());
    n.client_lost();
    assert_eq!(n.mode(), Mode::Unavailable);
    assert_eq!(n.endpoint_now().as_deref(), Ok("machine.sock"));
    assert_eq!(n.mode(), Mode::Hosted);
}

/// A program that never connects to its Node itself (the Mosaic box) rechecks now and then:
/// a client of a Node that went (another program hosted it for a while) hosts it here.
#[test]
fn recheck_hosts_the_node_once_the_one_it_used_went() {
    let f = Fake {
        running: RefCell::new(vec![Some("cli.sock".into()), Some("cli.sock".into()), None]),
        ..Default::default()
    };
    let n = MachineNode::open_with(&f, Options::new("data"));
    assert_eq!(n.mode(), Mode::Client);
    assert_eq!(n.recheck(), Mode::Client, "that Node still runs");
    assert!(f.starts.borrow().is_empty());
    assert_eq!(n.recheck(), Mode::Hosted, "gone: hosted here");
    assert_eq!(n.endpoint().as_deref(), Some("machine.sock"));
    assert_eq!(n.recheck(), Mode::Hosted, "a hosted Node stays");
    assert_eq!(f.starts.borrow().len(), 1);
    n.stop().unwrap();
    assert_eq!(
        n.recheck(),
        Mode::Unavailable,
        "a stopped one stays stopped"
    );
    assert_eq!(f.starts.borrow().len(), 1);
}

#[test]
fn client_only_picks_up_a_node_started_later() {
    let f = Fake {
        running: RefCell::new(vec![None, Some("later.sock".into())]),
        ..Default::default()
    };
    let mut o = Options::new("data");
    o.hosting = Hosting::ClientOnly;
    let n = MachineNode::open_with(&f, o);
    assert_eq!(n.mode(), Mode::Unavailable);
    assert!(n.reason().unwrap().contains("client only"));
    assert_eq!(n.endpoint_now().as_deref(), Ok("later.sock"));
    assert_eq!(n.mode(), Mode::Client);
    assert!(f.starts.borrow().is_empty());
}

#[test]
fn the_hosting_setting_parses() {
    assert_eq!("host".parse(), Ok(Hosting::Host));
    assert_eq!("client-only".parse(), Ok(Hosting::ClientOnly));
    assert!("maybe".parse::<Hosting>().is_err());
    assert_eq!(Hosting::default(), Hosting::Host);
    assert_eq!(Hosting::ClientOnly.as_str(), "client-only");
}

#[test]
fn a_hosted_node_joins_leaves_and_checks_tokens() {
    let f = Fake::default();
    let n = MachineNode::open_with(&f, Options::new("data").product("Vesper"));
    let check = n.token_check("app:vesper-mosaic-display").expect("hosted");
    assert_eq!(check.engine(), "app:vesper-mosaic-display");
    assert!(!check.available(), "no site yet");
    n.set_site(Some("192.0.2.1:5960")).unwrap();
    n.join_with_code("482913").unwrap();
    n.search_sites();
    assert_eq!(n.sites_found()[0].server(), "192.0.2.1:5960");
    // The Node's refusal comes back as it said it.
    assert!(n.leave_site().unwrap_err().contains("locked"));
    assert_eq!(
        calls(),
        [
            "token_check app:vesper-mosaic-display",
            "set_site Some(\"192.0.2.1:5960\")",
            "join 482913",
            "search",
            "leave",
        ]
    );
    n.stop().unwrap();
    assert!(n.token_check("x").is_none());
    assert!(n.join_with_code("482913").unwrap_err().contains("stopped"));
}

#[test]
fn a_client_cant_change_the_machines_membership() {
    let f = Fake {
        running: RefCell::new(vec![Some("installed.sock".into())]),
        ..Default::default()
    };
    let n = MachineNode::open_with(&f, Options::new("data"));
    assert_eq!(n.mode(), Mode::Client);
    let e = n.join_with_code("482913").unwrap_err();
    assert!(
        e.starts_with(NOT_HOSTED) && e.contains("installed.sock"),
        "{e}"
    );
    assert!(n.set_site(None).is_err());
    assert!(n.leave_site().is_err());
    assert!(n.token_check("x").is_none());
    assert!(n.sites_found().is_empty());
    n.search_sites();
    assert!(calls().is_empty(), "nothing reached a Node: {:?}", calls());
}

#[test]
fn the_product_goes_to_the_real_backend() {
    let o = Options::new("data").product("Vesper Mosaic Display");
    assert_eq!(o.product.as_deref(), Some("Vesper Mosaic Display"));
    assert_eq!(Options::new("data").product, None);
}

/// A refused or lost Node reads as a hosting failure only while hosting is wanted (R9 A4-2).
#[test]
fn hosting_failed_says_why_only_when_a_node_was_wanted() {
    let refused = Fake {
        machine: Some(io::ErrorKind::PermissionDenied),
        user: Some(io::ErrorKind::PermissionDenied),
        ..Default::default()
    };
    let n = MachineNode::open_with(&refused, Options::new("data"));
    let why = n.hosting_failed().expect("a failure");
    assert!(why.contains("couldn't start"), "{why}");
    n.stop().unwrap();
    assert_eq!(n.hosting_failed(), None, "stopped on purpose");

    let off = Fake {
        off: true,
        ..Default::default()
    };
    assert_eq!(
        MachineNode::open_with(&off, Options::new("data")).hosting_failed(),
        None
    );

    let mut o = Options::new("data");
    o.hosting = Hosting::ClientOnly;
    assert_eq!(
        MachineNode::open_with(&Fake::default(), o).hosting_failed(),
        None
    );

    let hosted = Fake::default();
    assert_eq!(
        MachineNode::open_with(&hosted, Options::new("data")).hosting_failed(),
        None
    );

    let lost = Fake {
        running: RefCell::new(vec![Some("installed.sock".into()), None]),
        ..Default::default()
    };
    let n = MachineNode::open_with(&lost, Options::new("data"));
    assert_eq!(n.hosting_failed(), None);
    n.client_lost();
    assert!(n.hosting_failed().unwrap().contains("gone"));
}

/// A machine whose `start` is refused at first, then waits until the test lets it go.
struct Slow {
    starts: AtomicUsize,
    entered: Mutex<Option<std::sync::mpsc::Sender<()>>>,
    release: Mutex<Option<std::sync::mpsc::Receiver<()>>>,
}

impl Backend for Slow {
    type Handle = FakeHandle;
    fn node_off(&self) -> bool {
        false
    }
    fn running_node(&self) -> Option<String> {
        None
    }
    fn start(&self, place: PlaceKind, _state: &Path) -> io::Result<FakeHandle> {
        if self.starts.fetch_add(1, Ordering::SeqCst) < 2 {
            return Err(io::Error::other("refused"));
        }
        if let Some(tx) = lock(&self.entered).take() {
            let _ = tx.send(());
        }
        if let Some(rx) = lock(&self.release).take() {
            let _ = rx.recv();
        }
        Ok(FakeHandle(place))
    }
    fn already_running(&self, _e: &io::Error) -> bool {
        false
    }
}

/// Deciding again (starting the Node) doesn't hold the state its readers need: `mode()` and
/// `reason()` answer while a start is under way (R9 A6-3). A Node started after `stop()` is
/// stopped again.
#[test]
fn readers_dont_wait_for_a_node_starting() {
    let (entered_tx, entered) = std::sync::mpsc::channel();
    let (release, release_rx) = std::sync::mpsc::channel();
    let slow = Slow {
        starts: AtomicUsize::new(0),
        entered: Mutex::new(Some(entered_tx)),
        release: Mutex::new(Some(release_rx)),
    };
    let n = Arc::new(MachineNode::open_with(slow, Options::new("data")));
    assert_eq!(n.mode(), Mode::Unavailable);
    let deciding = {
        let n = n.clone();
        std::thread::spawn(move || n.endpoint_now())
    };
    entered
        .recv_timeout(std::time::Duration::from_secs(10))
        .expect("start called");
    let (tx, rx) = std::sync::mpsc::channel();
    {
        let n = n.clone();
        std::thread::spawn(move || {
            let _ = tx.send((n.mode(), n.reason().is_some()));
        });
    }
    let read = rx.recv_timeout(std::time::Duration::from_secs(5));
    if read.is_err() {
        release.send(()).unwrap();
        let _ = deciding.join();
        panic!("mode() waited for the Node to start");
    }
    // Stop while the start is under way: the Node it brings up must not stay.
    let before = STOPS.load(Ordering::SeqCst);
    n.stop().unwrap();
    release.send(()).unwrap();
    let got = deciding.join().unwrap();
    assert_eq!(read.unwrap(), (Mode::Unavailable, true));
    assert!(got.is_err(), "{got:?}");
    assert!(
        STOPS.load(Ordering::SeqCst) > before,
        "the surplus Node stopped"
    );
    assert_eq!(n.mode(), Mode::Unavailable);
    assert_eq!(n.reason().as_deref(), Some("stopped"));
}
