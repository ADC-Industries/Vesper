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
    /// A client connects to its Node ([`FakeClient`]); else the default backend's none.
    clients: bool,
}

/// What the fake client's Node does (this test's thread).
#[derive(Default)]
struct ClientState {
    /// The next call on the connection fails (the Node restarted), once.
    broken: bool,
    /// The hold is refused.
    refuse_hold: bool,
    /// The next notices read says some were lost, once.
    lost: bool,
    notices: Vec<Notice>,
}

thread_local! {
    /// The hosted Node ended by itself, until one is started.
    static ENDED: RefCell<Option<String>> = const { RefCell::new(None) };
    static CLIENT: RefCell<ClientState> = RefCell::new(ClientState::default());
}

/// A client's connection to the fake Node: its calls go to [`CALLS`].
struct FakeClient;

impl FakeClient {
    fn call(what: String) -> io::Result<()> {
        called(what);
        CLIENT.with(|c| {
            if std::mem::take(&mut c.borrow_mut().broken) {
                Err(io::Error::new(io::ErrorKind::BrokenPipe, "the Node went"))
            } else {
                Ok(())
            }
        })
    }
}

impl ClientNode for FakeClient {
    fn hold_site(&self, reason: &str) -> io::Result<()> {
        Self::call(format!("hold {reason}"))?;
        if CLIENT.with(|c| c.borrow().refuse_hold) {
            return Err(io::Error::other("unknown request site_hold"));
        }
        Ok(())
    }
    fn release_site(&self) -> io::Result<()> {
        Self::call("release".into())
    }
    fn sites(&self) -> io::Result<Vec<RememberedSite>> {
        Self::call("sites".into())?;
        Ok(vec![
            remembered("site-1", "Church A", true),
            remembered("site-2", "Church B", false),
        ])
    }
    fn notices_since(&self, after: u64) -> io::Result<(Vec<Notice>, u64, bool)> {
        Self::call(format!("notices {after}"))?;
        Ok(CLIENT.with(|c| {
            let mut c = c.borrow_mut();
            let from = (after as usize).min(c.notices.len());
            let lost = std::mem::take(&mut c.lost);
            (c.notices[from..].to_vec(), c.notices.len() as u64, lost)
        }))
    }
}

static STOPS: AtomicUsize = AtomicUsize::new(0);

thread_local! {
    /// What the hosted fake was asked to do, in order (this test's thread).
    static CALLS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

thread_local! {
    /// The hosted fake's notices so far (this test's thread); `seq` is their count.
    static NOTICES: RefCell<Vec<Notice>> = const { RefCell::new(Vec::new()) };
}

fn notice(event: &str, fields: serde_json::Value) -> Notice {
    Notice {
        event: event.into(),
        text: format!("{event} happened"),
        at: 1_800_000_000,
        fields,
    }
}

fn remembered(slot: &str, name: &str, active: bool) -> RememberedSite {
    RememberedSite {
        slot: slot.into(),
        // Each slot its own id: `site-2` → `0000000000000002`.
        id: format!("{:0>16}", slot.trim_start_matches("site-")),
        name: name.into(),
        server: "192.0.2.1:5960".into(),
        last_address: None,
        active,
        found: true,
        locked: false,
        revoked: false,
        damaged: false,
        joined: true,
        last_active: 0,
        via: SiteVia::Lan,
        link: None,
    }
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
    fn device_spki_hex(&self) -> Option<String> {
        Some("3059301306072a8648ce3d0201".into())
    }
    fn ended(&self) -> Option<String> {
        ENDED.with(|e| e.borrow().clone())
    }
    fn token_check(&self, engine: &str) -> Arc<TokenCheck> {
        called(format!("token_check {engine}"));
        TokenCheck::builder(engine).keys(|| None).build()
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
    fn sites(&self) -> Vec<RememberedSite> {
        vec![
            remembered("site-1", "Church A", true),
            remembered("site-2", "Church B", false),
        ]
    }
    fn switch_site(&self, which: &str) -> Result<(), String> {
        called(format!("switch {which}"));
        Ok(())
    }
    fn forget_site(&self, which: &str) -> Result<(), String> {
        called(format!("forget {which}"));
        Err("refused: the active site".into())
    }
    fn set_own_site_manager(&self, sm: Option<(&Path, &str)>) {
        called(format!(
            "own_site_manager {:?}",
            sm.map(|(d, s)| (d.display().to_string(), s.to_string()))
        ));
    }
    fn notices_since(&self, seq: u64) -> (Vec<Notice>, u64) {
        NOTICES.with(|n| {
            let all = n.borrow();
            let from = (seq as usize).min(all.len());
            (all[from..].to_vec(), all.len() as u64)
        })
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
        ENDED.with(|e| *e.borrow_mut() = None);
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
    fn connect_client(&self, endpoint: &str, app: &str) -> io::Result<Box<dyn ClientNode + Send>> {
        if !self.clients {
            return Err(io::Error::new(io::ErrorKind::Unsupported, "no clients"));
        }
        called(format!("connect {endpoint} as {app}"));
        Ok(Box::new(FakeClient))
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
    // Its device key, for the Site Manager beside it (`host::Config::host`).
    assert_eq!(n.host_spki().as_deref(), Some("3059301306072a8648ce3d0201"));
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
    // A client's Node isn't this program's: no key for a Site Manager beside it.
    assert_eq!(n.host_spki(), None);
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
fn a_hosted_node_that_ended_is_started_again() {
    let f = Fake::default();
    let n = MachineNode::open_with(&f, Options::new("data"));
    assert!(!n.revive(), "it runs");
    assert_eq!(f.starts.borrow().len(), 1);
    ENDED.with(|e| *e.borrow_mut() = Some("its thread panicked".into()));
    assert_eq!(
        n.recheck(),
        Mode::Hosted,
        "looking again leaves it as it is"
    );
    assert!(n.revive());
    assert_eq!((n.mode(), n.ended()), (Mode::Hosted, None));
    assert_eq!(f.starts.borrow().len(), 2);
    assert!(!n.revive());
    n.stop().unwrap();
    assert!(!n.revive(), "a stopped one stays stopped");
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
    // The Site Manager this program runs beside it.
    n.set_own_site_manager(Some((Path::new("sm"), "127.0.0.1:5960")))
        .unwrap();
    n.set_own_site_manager(None).unwrap();
    assert_eq!(
        calls(),
        [
            "token_check app:vesper-mosaic-display",
            "set_site Some(\"192.0.2.1:5960\")",
            "join 482913",
            "search",
            "leave",
            "own_site_manager Some((\"sm\", \"127.0.0.1:5960\"))",
            "own_site_manager None",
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
    assert!(n.set_own_site_manager(None).is_err());
    assert!(n.token_check("x").is_none());
    assert!(n.sites_found().is_empty());
    n.search_sites();
    assert!(calls().is_empty(), "nothing reached a Node: {:?}", calls());
}

#[test]
fn the_carrier_goes_to_the_real_backend() {
    let o = Options::new("data")
        .product("Vesper Mosaic Display")
        .carrier(Carrier::vesper("vesper-mosaic-display", "0.4.4"));
    assert_eq!(o.product.as_deref(), Some("Vesper Mosaic Display"));
    assert_eq!(Idn::from(&o).carrier, o.carrier);
    assert_eq!(Options::new("data").carrier, None);
}

/// Vesper's release products are names IDN takes (`host::start` refuses others), and the key
/// is the automation key's.
#[test]
fn vesper_carriers_are_valid_for_idn() {
    for product in ["vesper", "vesper-mosaic-display"] {
        let c = Carrier::vesper(product, "1.2.3");
        assert!(
            idn_open_protocol::release::valid_product(&c.product),
            "{product}"
        );
        let key =
            vesper_releases::sign::PublicKey::parse(vesper_releases::sign::AUTOMATION_KEY).unwrap();
        assert_eq!(c.release_key, key.ed25519());
    }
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

/// A Vesper server's Node never switches sites by itself; boxes and Launcher PCs keep the
/// Node's own setting (on by default).
#[test]
fn the_auto_switch_goes_to_the_hosting_config() {
    let place = Place {
        state: PathBuf::from("data/idn-node"),
        endpoint: "node.sock".into(),
        system: false,
    };
    let server = Options::new("data")
        .product("Vesper")
        .carrier(Carrier::vesper("vesper", "0.5.1"))
        .never_auto_switch();
    assert_eq!(server.auto_switch, Some(false));
    let cfg = Idn::from(&server).config(place.clone());
    assert!(cfg.link, "the machine's one link");
    assert_eq!(
        cfg.local_api,
        Some(LINK_API),
        "the local API for the machine's other programs (the Launcher)"
    );
    assert_eq!(cfg.auto_switch, Some(false));
    // IDN's programs folder is the process's (set by `programs::init`, else the program's
    // own): never one IDN would refuse as differing from it.
    assert_eq!(cfg.programs_dir, crate::programs::dir());
    assert!(cfg.programs_dir.is_some());
    assert_eq!(cfg.product.as_deref(), Some("vesper"));
    assert_eq!(cfg.product_version.as_deref(), Some("0.5.1"));
    assert_eq!(
        cfg.release_key,
        Some(Carrier::vesper("vesper", "0.5.1").release_key)
    );
    let boxed = Options::new("data").product("Vesper Mosaic Display");
    let cfg = Idn::from(&boxed).config(place.clone());
    assert!(cfg.link, "the machine's one link");
    assert_eq!(cfg.local_api, Some(LINK_API));
    assert_eq!(cfg.auto_switch, None);
    // No carrier: IDN takes no releases for the Node.
    assert_eq!(
        (cfg.product, cfg.release_key, cfg.product_version),
        (None, None, None)
    );
    // A test's Node on a port of its own; or none.
    let mut own = Options::new("data");
    own.link_api = None;
    assert_eq!(Idn::from(&own).config(place).local_api, None);
    assert_eq!(
        api_token_path(Path::new("/var/lib/vesper")),
        Path::new("/var/lib/vesper/idn-node/api.token")
    );
}

#[test]
fn a_hosted_node_lists_switches_and_forgets_remembered_sites() {
    let f = Fake::default();
    let n = MachineNode::open_with(&f, Options::new("data"));
    let sites = n.sites();
    assert_eq!(sites.len(), 2);
    assert!(sites[0].active && !sites[1].active);
    n.switch_site("Church B").unwrap();
    // The Node's refusal comes back as it said it.
    assert!(n.forget_site("site-1").unwrap_err().contains("active"));
    assert_eq!(calls(), ["switch Church B", "forget site-1"]);

    let client = Fake {
        running: RefCell::new(vec![Some("installed.sock".into())]),
        ..Default::default()
    };
    let c = MachineNode::open_with(&client, Options::new("data"));
    assert!(c.sites().is_empty());
    assert!(c.switch_site("site-2").unwrap_err().starts_with(NOT_HOSTED));
    assert!(c.forget_site("site-2").is_err());
    assert_eq!(c.site_notice(), None);
}

/// The latest site notice is kept until a newer one; other notices don't replace it.
#[test]
fn the_latest_site_notice_is_kept() {
    let f = Fake::default();
    let n = MachineNode::open_with(&f, Options::new("data"));
    assert_eq!(n.site_notice(), None);
    NOTICES.with(|v| {
        v.borrow_mut().extend([
            notice("clock_lost", serde_json::json!({})),
            notice(
                "site_switched",
                serde_json::json!({"from": "a1", "to": "b2", "from_name": "Church A",
                    "to_name": "Church B", "why": "auto"}),
            ),
        ])
    });
    let s = n.site_notice().expect("a switch");
    assert_eq!(s.kind, SiteNoticeKind::Switched);
    assert_eq!(
        (s.site.as_deref(), s.from.as_deref(), s.auto),
        (Some("Church B"), Some("Church A"), true)
    );
    // Read once: the place moved on, the notice stays.
    NOTICES.with(|v| {
        v.borrow_mut()
            .push(notice("clock_ok", serde_json::json!({})))
    });
    assert_eq!(n.site_notice(), Some(s));
    // A revocation names its site by id: shown as the remembered site's name (T1).
    NOTICES.with(|v| {
        v.borrow_mut().push(notice(
            "site_revoked",
            serde_json::json!({"site": "0000000000000002", "server": "192.0.2.30"}),
        ))
    });
    let r = n.site_notice().unwrap();
    assert_eq!(
        (r.kind, r.site.as_deref(), r.auto),
        (SiteNoticeKind::Revoked, Some("Church B"), false)
    );
    // A site the Node doesn't remember (any more): its id.
    NOTICES.with(|v| {
        v.borrow_mut().push(notice(
            "site_revoked",
            serde_json::json!({"site": "c3c3c3c3c3c3c3c3", "server": "192.0.2.30"}),
        ))
    });
    let r = n.site_notice().unwrap();
    assert_eq!(r.site.as_deref(), Some("c3c3c3c3c3c3c3c3"));
}

/// `why` is exactly `hand` or `auto`; `from`/`to` are site ids (named from the remembered
/// sites when the notice has no names), `from` null when no site was active (T1).
#[test]
fn site_notices_read_exactly() {
    let sites = [
        remembered("site-1", "Church A", false),
        remembered("site-2", "Church B", true),
    ];
    let by_hand = SiteNotice::of(
        &notice(
            "site_switched",
            serde_json::json!({"from": "0000000000000001", "to": "0000000000000002",
                "why": "hand"}),
        ),
        &sites,
    )
    .unwrap();
    assert_eq!(
        (
            by_hand.site.as_deref(),
            by_hand.from.as_deref(),
            by_hand.auto
        ),
        (Some("Church B"), Some("Church A"), false)
    );
    // Only `auto` itself is the auto-switch.
    for why in ["hand", "automatic", "auto-switch", "AUTO"] {
        let n = SiteNotice::of(
            &notice("site_switched", serde_json::json!({"to": "b2", "why": why})),
            &sites,
        )
        .unwrap();
        assert!(!n.auto, "{why}");
    }
    // None active before: no `from`; an id not remembered stays the id.
    let first = SiteNotice::of(
        &notice(
            "site_switched",
            serde_json::json!({"from": null, "to": "ffffffffffffffff", "why": "auto"}),
        ),
        &sites,
    )
    .unwrap();
    assert_eq!(
        (first.site.as_deref(), first.from, first.auto),
        (Some("ffffffffffffffff"), None, true)
    );
    // A revocation's `site` is an id, never a name: a `name` field isn't read.
    let revoked = SiteNotice::of(
        &notice(
            "site_revoked",
            serde_json::json!({"site": "0000000000000001", "name": "Elsewhere"}),
        ),
        &sites,
    )
    .unwrap();
    assert_eq!(revoked.site.as_deref(), Some("Church A"));
    let no_id = SiteNotice::of(
        &notice("site_revoked", serde_json::json!({"server": "192.0.2.30"})),
        &[],
    )
    .unwrap();
    assert_eq!(no_id.site.as_deref(), Some("192.0.2.30"));
    let many = SiteNotice::of(
        &notice("too_many_sites", serde_json::json!({"max": 8})),
        &[],
    )
    .unwrap();
    assert_eq!((many.kind, many.max), (SiteNoticeKind::TooMany, Some(8)));
    assert!(SiteNotice::of(&notice("revoked", serde_json::json!({})), &[]).is_none());
}

#[test]
fn a_revocation_is_shown_until_the_site_lets_the_machine_in_again() {
    let told = |kept: &mut Option<SiteNotice>, fields| {
        SiteNotice::told(kept, &notice("site_revoked", fields), &[]);
    };
    let mut kept = None;
    told(&mut kept, serde_json::json!({"site": "a1"}));
    assert_eq!(kept.as_ref().unwrap().site.as_deref(), Some("a1"));
    // Another site's end leaves it; its own ends it, and is nothing to show itself.
    told(&mut kept, serde_json::json!({"site": "b2", "over": true}));
    assert!(kept.is_some());
    told(&mut kept, serde_json::json!({"site": "a1", "over": true}));
    assert!(kept.is_none());
    told(&mut kept, serde_json::json!({"site": "a1", "over": true}));
    assert!(kept.is_none());
}

#[test]
fn remembered_sites_and_notices_go_on_the_wire() {
    let mut r = remembered("site-3", "Chapel", false);
    r.revoked = true;
    let w = site_to_wire(&r);
    assert_eq!(w.name, "Chapel");
    assert!(w.revoked && !w.active && w.joined);
    r.id.clear();
    assert_eq!(site_to_wire(&r).id, None, "waiting to join: no id yet");

    let f = Fake::default();
    let n = MachineNode::open_with(&f, Options::new("data"));
    NOTICES.with(|v| {
        v.borrow_mut().push(notice(
            "site_switched",
            serde_json::json!({"to_name": "Church B", "why": "auto"}),
        ))
    });
    let (sites, notice) = n.sites_wire();
    assert_eq!(sites.len(), 2);
    let notice = notice.unwrap();
    assert_eq!(notice.kind, protocol::IdnSiteNoticeKind::Switched);
    assert_eq!(
        (notice.site.as_deref(), notice.auto),
        (Some("Church B"), true)
    );
}

/// A machine whose installed Node answers, its client connecting to it.
fn client_of_installed() -> Fake {
    Fake {
        running: RefCell::new(vec![Some("installed.sock".into())]),
        clients: true,
        ..Default::default()
    }
}

fn server_options() -> Options {
    Options::new("data").product("Vesper").never_auto_switch()
}

/// A Vesper server that is a client of another program's Node holds its auto-switch back right
/// after connecting, again after a reconnect, and lets go at a clean stop.
#[test]
fn a_client_holds_the_auto_switch_and_again_after_a_reconnect() {
    let f = client_of_installed();
    let n = MachineNode::open_with(&f, server_options());
    assert_eq!(n.mode(), Mode::Client);
    assert_eq!(
        calls(),
        [
            "connect installed.sock as Vesper",
            "hold presentation server",
            "notices 0",
        ]
    );
    // Kept: the same connection, no second hold.
    n.keep();
    assert_eq!(calls().len(), 4);
    assert_eq!(calls()[3], "notices 0");
    // The Node restarted: the failed call drops the connection, the next keep connects and
    // holds again.
    CLIENT.with(|c| c.borrow_mut().broken = true);
    n.keep();
    n.keep();
    assert_eq!(
        calls()[4..],
        [
            "notices 0",
            "connect installed.sock as Vesper",
            "hold presentation server",
            "notices 0",
        ]
    );
    n.stop().unwrap();
    assert_eq!(calls().last().map(String::as_str), Some("release"));
    // Stopped: nothing more reaches the Node.
    let before = calls().len();
    n.keep();
    assert!(n.sites().is_empty());
    n.stop().unwrap();
    assert_eq!(calls().len(), before);
}

/// No hold without `Some(false)` (a display box keeps the Node's own setting), nor while the
/// Node is hosted here (the hosting config carries it).
#[test]
fn no_hold_when_hosted_or_the_setting_is_the_nodes() {
    let f = client_of_installed();
    let n = MachineNode::open_with(&f, Options::new("data").product("Vesper Mosaic Display"));
    assert_eq!(n.mode(), Mode::Client);
    n.stop().unwrap();
    assert_eq!(
        calls(),
        [
            "connect installed.sock as Vesper Mosaic Display",
            "notices 0"
        ],
        "no hold, nothing to let go"
    );

    CALLS.with(|c| c.borrow_mut().clear());
    let hosted = Fake {
        clients: true,
        ..Default::default()
    };
    let n = MachineNode::open_with(&hosted, server_options());
    assert_eq!(n.mode(), Mode::Hosted);
    n.keep();
    let _ = n.sites();
    n.stop().unwrap();
    assert!(
        calls()
            .iter()
            .all(|c| !c.starts_with("connect") && !c.starts_with("hold")),
        "{:?}",
        calls()
    );
}

/// A client that becomes one later (its Node started after this program) holds right then.
#[test]
fn a_client_found_later_holds_too() {
    let f = Fake {
        running: RefCell::new(vec![None, Some("later.sock".into())]),
        clients: true,
        ..Default::default()
    };
    let mut o = server_options();
    o.hosting = Hosting::ClientOnly;
    let n = MachineNode::open_with(&f, o);
    assert_eq!(n.mode(), Mode::Unavailable);
    assert!(calls().is_empty());
    assert_eq!(n.endpoint_now().as_deref(), Ok("later.sock"));
    assert_eq!(
        calls()[..2],
        ["connect later.sock as Vesper", "hold presentation server"]
    );
}

/// A refused hold (an older Node) is logged once: the connection stays, for the sites and
/// notices, and nothing is let go at stop.
#[test]
fn a_refused_hold_keeps_the_connection() {
    CLIENT.with(|c| c.borrow_mut().refuse_hold = true);
    let f = client_of_installed();
    let n = MachineNode::open_with(&f, server_options());
    n.keep();
    assert_eq!(n.sites().len(), 2);
    n.stop().unwrap();
    assert_eq!(
        calls(),
        [
            "connect installed.sock as Vesper",
            "hold presentation server",
            "notices 0",
            "notices 0",
            "sites",
        ]
    );
}

/// A client's sites and site notices read over its connection, named from the sites by id
/// (T1), the place passed back; a gap in the notices reads the sites again.
#[test]
fn a_client_reads_sites_and_notices() {
    let f = client_of_installed();
    let n = MachineNode::open_with(&f, server_options());
    let sites = n.sites();
    assert_eq!(sites.len(), 2);
    assert!(sites[0].active);
    assert_eq!(n.site_notice(), None);
    CLIENT.with(|c| {
        c.borrow_mut().notices.extend([
            notice("clock_lost", serde_json::json!({})),
            notice(
                "site_switched",
                serde_json::json!({"from": "0000000000000001", "to": "0000000000000002",
                    "why": "auto"}),
            ),
        ])
    });
    let s = n.site_notice().expect("a switch");
    assert_eq!(
        (s.kind, s.site.as_deref(), s.from.as_deref(), s.auto),
        (
            SiteNoticeKind::Switched,
            Some("Church B"),
            Some("Church A"),
            true
        )
    );
    // The place moved on: asked from 2 next, the notice kept.
    assert_eq!(n.site_notice(), Some(s.clone()));
    let c = calls();
    assert!(
        c.ends_with(&["notices 0".into(), "sites".into(), "notices 2".into()]),
        "{c:?}"
    );
    // Some missed: the sites are read again though no notice came.
    CLIENT.with(|c| c.borrow_mut().lost = true);
    assert_eq!(n.site_notice(), Some(s));
    assert!(
        calls().ends_with(&["notices 2".into(), "sites".into()]),
        "{:?}",
        calls()
    );
    // On the wire as a hosted Node's.
    let (wire, notice) = n.sites_wire();
    assert_eq!(wire.len(), 2);
    assert_eq!(notice.unwrap().site.as_deref(), Some("Church B"));
    // Membership changes stay the hosting program's.
    assert!(n.switch_site("site-2").unwrap_err().starts_with(NOT_HOSTED));
}

/// A client's remembered sites as a hosted Node's.
#[test]
// IDN's client type is non-exhaustive: built from its default.
#[allow(clippy::field_reassign_with_default)]
fn client_sites_map_to_the_hosted_type() {
    let mut r = idn_open_protocol::node::sites::RememberedSite::default();
    r.slot = "site-3".into();
    r.id = "00000000000000c3".into();
    r.name = "Chapel".into();
    r.server = "192.0.2.3:5960".into();
    r.last_address = Some("192.0.2.3".into());
    r.found = true;
    r.joined = true;
    r.last_active = 1_800_000_000;
    let m = remembered_of(&r);
    assert_eq!(
        (m.slot.as_str(), m.id.as_str(), m.name.as_str()),
        ("site-3", "00000000000000c3", "Chapel")
    );
    assert_eq!(m.last_address.as_deref(), Some("192.0.2.3"));
    assert!(m.found && m.joined && !m.active && !m.revoked && !m.locked);
    assert_eq!(m.last_active, 1_800_000_000);
}

/// A release the Site Manager offers a hosted Node is refused with why (the install fails
/// rather than counting as done).
#[test]
fn an_offered_release_is_refused() {
    let m = idn_open_protocol::release::Manifest {
        version: "9.9.9".into(),
        notes: String::new(),
        created: 1_800_000_000,
        key: "00".repeat(32),
        product: "vesper".into(),
        packages: Vec::new(),
        track: "stable".into(),
    };
    let e = refuse_host_release(&m, Path::new("package.deb")).unwrap_err();
    assert_eq!(e.to_string(), HOST_RELEASE_REFUSED);
}
