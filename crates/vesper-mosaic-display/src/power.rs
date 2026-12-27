//! Display power (`docs/MOSAIC-DISPLAY-PLAN.md` §2 "Power", owner decision 7): `POST power`
//! switches a screen's display off and on with DPMS through the display source
//! ([`DisplaySource::set_power`]: the KMS connector's `DPMS` property on Linux) and, where a
//! screen has it switched on, with HDMI-CEC (the Linux kernel's `/dev/cecN`: *Standby* and
//! *Image View On* to the TV, and *Give Device Power Status* to read whether it is on).
//!
//! CEC is off by default per screen (`cec` in `POST power`). Which CEC device reaches which
//! screen: an adapter that names its DRM connector (the kernel's connector info, a GPU with CEC
//! on its HDMI) goes with that screen; adapters that don't (a USB-CEC adapter) go to the
//! connected screens left, one each, by number. Every screen is on when the box starts.

use crate::screens::Screens;
use displays::DisplaySource;
use protocol::mosaic::MosaicPowerState;
use protocol::mosaic_box::{BoxPower, BoxScreenPower, BoxState};
use protocol::{ApiError, ErrorCode};
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// A CEC adapter of the box.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CecAdapter {
    /// Its device (`/dev/cec0`).
    pub path: String,
    /// The DRM card number and connector id it is wired to, when it says (absent: a USB
    /// adapter, or a kernel before connector info).
    pub connector: Option<(u32, u32)>,
}

/// The box's HDMI-CEC adapters.
pub trait Cec: Send + Sync + 'static {
    /// The adapters now.
    fn adapters(&self) -> Vec<CecAdapter>;
    /// *Image View On* to the TV: it comes out of standby and shows this input.
    fn wake(&self, path: &str) -> anyhow::Result<()>;
    /// *Standby* to the TV.
    fn standby(&self, path: &str) -> anyhow::Result<()>;
    /// *Give Device Power Status* to the TV (blocks up to about a second).
    fn power_status(&self, path: &str) -> anyhow::Result<MosaicPowerState>;
}

/// No CEC (not Linux, or tests).
pub struct NoCec;

impl Cec for NoCec {
    fn adapters(&self) -> Vec<CecAdapter> {
        Vec::new()
    }
    fn wake(&self, _: &str) -> anyhow::Result<()> {
        anyhow::bail!("no HDMI-CEC on this box")
    }
    fn standby(&self, _: &str) -> anyhow::Result<()> {
        anyhow::bail!("no HDMI-CEC on this box")
    }
    fn power_status(&self, _: &str) -> anyhow::Result<MosaicPowerState> {
        anyhow::bail!("no HDMI-CEC on this box")
    }
}

/// The platform's CEC: the kernel's on Linux, none elsewhere.
pub fn platform_cec() -> Arc<dyn Cec> {
    #[cfg(target_os = "linux")]
    {
        Arc::new(linux::LinuxCec::new("/dev"))
    }
    #[cfg(not(target_os = "linux"))]
    {
        Arc::new(NoCec)
    }
}

/// What keeps a box's displays awake while it runs (Windows: the thread's execution state and
/// the screen saver, lane D11), let go while every screen is meant to be off and taken again
/// when one is switched on. The one seam the power-off path goes through; nothing on Linux.
pub trait DisplayHold: Send + Sync + 'static {
    /// Some screen is meant to be on: keep the displays awake.
    fn take(&self);
    /// Every screen is meant to be off: let the system blank them.
    fn release(&self);
}

/// No hold (Linux: KMS has no screen saver or idle blanking of its own).
pub struct NoHold;

impl DisplayHold for NoHold {
    fn take(&self) {}
    fn release(&self) {}
}

/// How often the TV's power is asked over CEC while nothing is switched.
pub const TV_ASK_EVERY: Duration = Duration::from_secs(60);
/// The adapters are listed again this often.
const ADAPTERS_EVERY: Duration = Duration::from_secs(10);

#[derive(Clone, Debug)]
struct ScreenPower {
    on: bool,
    cec: bool,
    /// DPMS took the last switch.
    dpms_ok: bool,
    problem: Option<String>,
    /// The TV's answer, and when it was asked.
    tv: Option<(MosaicPowerState, Instant)>,
}

impl Default for ScreenPower {
    fn default() -> Self {
        ScreenPower {
            on: true,
            cec: false,
            dpms_ok: true,
            problem: None,
            tv: None,
        }
    }
}

struct Inner {
    /// By connector.
    screens: HashMap<String, ScreenPower>,
    adapters: Option<(Vec<CecAdapter>, Instant)>,
}

/// The box's display power (see the module docs).
pub struct Power {
    source: Arc<dyn DisplaySource>,
    cec: Arc<dyn Cec>,
    hold: Arc<dyn DisplayHold>,
    inner: Mutex<Inner>,
    /// One switch at a time ([`Power::set`]); `inner` is not held across its DPMS and CEC
    /// calls (CEC blocks about a second per TV that doesn't answer), so `GET state` and `GET
    /// box` don't wait for them.
    switching: Mutex<()>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

/// The DRM card number of a card's device (`/dev/dri/card1` → 1).
fn card_number(card: &Path) -> Option<u32> {
    card.file_name()?
        .to_str()?
        .strip_prefix("card")?
        .parse()
        .ok()
}

impl Power {
    /// Power for the displays of `source`, with `cec`.
    pub fn new(source: Arc<dyn DisplaySource>, cec: Arc<dyn Cec>) -> Arc<Power> {
        Power::with_hold(source, cec, Arc::new(NoHold))
    }

    /// The same, with the platform's [`DisplayHold`].
    pub fn with_hold(
        source: Arc<dyn DisplaySource>,
        cec: Arc<dyn Cec>,
        hold: Arc<dyn DisplayHold>,
    ) -> Arc<Power> {
        Arc::new(Power {
            source,
            cec,
            hold,
            inner: Mutex::new(Inner {
                screens: HashMap::new(),
                adapters: None,
            }),
            switching: Mutex::new(()),
        })
    }

    fn adapters(&self, inner: &mut Inner) -> Vec<CecAdapter> {
        if let Some((a, at)) = &inner.adapters
            && at.elapsed() < ADAPTERS_EVERY
        {
            return a.clone();
        }
        let a = self.cec.adapters();
        inner.adapters = Some((a.clone(), Instant::now()));
        a
    }

    /// The CEC adapters, by device.
    pub fn cec_devices(&self) -> Vec<String> {
        let mut inner = lock(&self.inner);
        self.adapters(&mut inner)
            .into_iter()
            .map(|a| a.path)
            .collect()
    }

    /// Which adapter reaches which screen's display: connector → device. `screens`: (number,
    /// connector, connected).
    fn cec_map(
        &self,
        inner: &mut Inner,
        screens: &[(u32, String, bool)],
    ) -> HashMap<String, String> {
        let adapters = self.adapters(inner);
        let mut map = HashMap::new();
        if adapters.is_empty() {
            return map;
        }
        let displays = self.source.list();
        let mut loose = Vec::new();
        for a in &adapters {
            let wired = a.connector.and_then(|(card, id)| {
                displays
                    .iter()
                    .find(|d| d.connector_id == id && card_number(&d.card) == Some(card))
            });
            match wired {
                Some(d) => {
                    map.insert(d.connector.clone(), a.path.clone());
                }
                None => loose.push(a.path.clone()),
            }
        }
        let mut sorted: Vec<&(u32, String, bool)> = screens.iter().filter(|s| s.2).collect();
        sorted.sort_by_key(|s| s.0);
        let mut loose = loose.into_iter();
        for (_, connector, _) in sorted {
            if map.contains_key(connector) {
                continue;
            }
            match loose.next() {
                Some(p) => {
                    map.insert(connector.clone(), p);
                }
                None => break,
            }
        }
        map
    }

    /// `POST power`: switches one screen (`screen`) or all; `cec` switches CEC use for them.
    /// What went wrong is the screen's `problem` in `GET state`, not an error: the box keeps
    /// what it was told either way.
    pub fn set(&self, screens: &Screens, p: &BoxPower) -> Result<(), ApiError> {
        let state = screens.state();
        let all: Vec<(u32, String, bool)> = state
            .screens
            .iter()
            .map(|s| (s.number, s.connector.clone(), s.connected))
            .collect();
        let targets: Vec<&(u32, String, bool)> = match p.screen {
            Some(n) => vec![all.iter().find(|s| s.0 == n).ok_or_else(|| {
                ApiError::new(ErrorCode::NotFound, format!("this box has no screen {n}"))
            })?],
            None => all.iter().collect(),
        };
        let _one_at_a_time = lock(&self.switching);
        let displays = self.source.list();
        let (map, before): (HashMap<String, String>, Vec<ScreenPower>) = {
            let mut inner = lock(&self.inner);
            let map = self.cec_map(&mut inner, &all);
            let before = targets
                .iter()
                .map(|(_, c, _)| inner.screens.get(c).cloned().unwrap_or_default())
                .collect();
            (map, before)
        };
        for ((number, connector, connected), mut sp) in targets.into_iter().zip(before) {
            let mut tv_changed = false;
            if let Some(c) = p.cec {
                sp.cec = c;
            }
            sp.on = p.on;
            let mut problems = Vec::new();
            match displays.iter().find(|d| &d.connector == connector) {
                Some(d) => match self.source.set_power(d, p.on) {
                    Ok(()) => sp.dpms_ok = true,
                    Err(e) => {
                        sp.dpms_ok = false;
                        if *connected {
                            problems.push(format!("{e:#}"));
                        }
                    }
                },
                None => sp.dpms_ok = false,
            }
            if sp.cec && *connected {
                match map.get(connector) {
                    Some(dev) => {
                        let r = if p.on {
                            self.cec.wake(dev)
                        } else {
                            self.cec.standby(dev)
                        };
                        match r {
                            Ok(()) => tv_changed = true,
                            Err(e) => problems.push(format!("HDMI-CEC ({dev}): {e:#}")),
                        }
                    }
                    None => problems.push(
                        "HDMI-CEC: no CEC device for this screen (a USB-CEC adapter adds one)"
                            .into(),
                    ),
                }
            }
            sp.problem = (!problems.is_empty()).then(|| problems.join("; "));
            tracing::info!(display = %connector, screen = number, on = p.on, cec = sp.cec, problem = ?sp.problem, "display power");
            let mut inner = lock(&self.inner);
            let now = inner.screens.entry(connector.clone()).or_default();
            // The TV's answer: asked again after a switch it took, else the latest one
            // (`ask_tvs` may have stored one meanwhile).
            sp.tv = if tv_changed { None } else { now.tv };
            *now = sp;
        }
        // Every screen meant to be off: the platform may blank the displays.
        let any_on = {
            let inner = lock(&self.inner);
            all.iter()
                .any(|(_, c, _)| inner.screens.get(c).is_none_or(|sp| sp.on))
        };
        if any_on {
            self.hold.take();
        } else {
            self.hold.release();
        }
        // The TVs' answers after the switch (each asked once; they may still be changing).
        self.ask_tvs(screens, true);
        Ok(())
    }

    /// Asks the TVs of the screens that use CEC for their power, those not asked within
    /// [`TV_ASK_EVERY`] (`now`: all of them). Blocking (about a second per TV that doesn't
    /// answer); called off the API's threads (the hot-plug round).
    pub fn ask_tvs(&self, screens: &Screens, now: bool) {
        let state = screens.state();
        let all: Vec<(u32, String, bool)> = state
            .screens
            .iter()
            .map(|s| (s.number, s.connector.clone(), s.connected))
            .collect();
        let asks: Vec<(String, String)> = {
            let mut inner = lock(&self.inner);
            let map = self.cec_map(&mut inner, &all);
            inner
                .screens
                .iter()
                .filter(|(_, sp)| sp.cec)
                .filter(|(_, sp)| now || sp.tv.is_none_or(|(_, at)| at.elapsed() >= TV_ASK_EVERY))
                .filter_map(|(c, _)| map.get(c).map(|d| (c.clone(), d.clone())))
                .collect()
        };
        for (connector, dev) in asks {
            let st = self.cec.power_status(&dev).unwrap_or_else(|e| {
                tracing::debug!(display = %connector, "HDMI-CEC power status: {e:#}");
                MosaicPowerState::Unknown
            });
            if let Some(sp) = lock(&self.inner).screens.get_mut(&connector) {
                sp.tv = Some((st, Instant::now()));
            }
        }
    }

    /// Puts each screen's power into `GET state`'s screens.
    pub fn fill(&self, state: &mut BoxState) {
        let all: Vec<(u32, String, bool)> = state
            .screens
            .iter()
            .map(|s| (s.number, s.connector.clone(), s.connected))
            .collect();
        let mut inner = lock(&self.inner);
        let map = self.cec_map(&mut inner, &all);
        for s in &mut state.screens {
            let sp = inner.screens.get(&s.connector).cloned().unwrap_or_default();
            let device = map.get(&s.connector).cloned();
            let tv = sp
                .tv
                .filter(|_| sp.cec && device.is_some())
                .map(|(st, _)| st)
                .filter(|st| *st != MosaicPowerState::Unknown);
            let state = match tv {
                Some(st) => st,
                None if !s.connected || !sp.dpms_ok => MosaicPowerState::Unknown,
                None if sp.on => MosaicPowerState::On,
                None => MosaicPowerState::Standby,
            };
            s.power = Some(BoxScreenPower {
                on: sp.on,
                state,
                cec_device: device,
                cec: sp.cec,
                problem: sp.problem.clone(),
            });
        }
    }
}

#[cfg(target_os = "linux")]
pub mod linux {
    //! The Linux kernel's CEC API (`linux/cec.h`): one `/dev/cecN` per adapter, used through
    //! its ioctls. The box takes a Playback logical address on an adapter that has none (and
    //! lets it pick its own), else sends as the address it has; an adapter that can't take one
    //! sends as *Unregistered*, which the kernel lets through to the TV.

    use super::{CecAdapter, MosaicPowerState};
    use std::fs::File;
    use std::os::fd::AsRawFd;
    use std::path::PathBuf;

    #[repr(C)]
    struct Caps {
        driver: [u8; 32],
        name: [u8; 32],
        available_log_addrs: u32,
        capabilities: u32,
        version: u32,
    }

    #[repr(C)]
    struct LogAddrs {
        log_addr: [u8; 4],
        log_addr_mask: u16,
        cec_version: u8,
        num_log_addrs: u8,
        vendor_id: u32,
        flags: u32,
        osd_name: [u8; 15],
        primary_device_type: [u8; 4],
        log_addr_type: [u8; 4],
        all_device_types: [u8; 4],
        features: [[u8; 12]; 4],
    }

    #[repr(C)]
    struct Msg {
        tx_ts: u64,
        rx_ts: u64,
        len: u32,
        timeout: u32,
        sequence: u32,
        flags: u32,
        msg: [u8; 16],
        reply: u8,
        rx_status: u8,
        tx_status: u8,
        tx_arb_lost_cnt: u8,
        tx_nack_cnt: u8,
        tx_low_drive_cnt: u8,
        tx_error_cnt: u8,
    }

    #[repr(C)]
    struct ConnectorInfo {
        kind: u32,
        raw: [u32; 16],
    }

    // The kernel's sizes (`linux/cec.h`).
    const _: () = assert!(std::mem::size_of::<Caps>() == 76);
    const _: () = assert!(std::mem::size_of::<LogAddrs>() == 92);
    const _: () = assert!(std::mem::size_of::<Msg>() == 56);
    const _: () = assert!(std::mem::size_of::<ConnectorInfo>() == 68);

    const fn ioc(dir: u64, nr: u64, size: usize) -> u64 {
        (dir << 30) | ((size as u64) << 16) | ((b'a' as u64) << 8) | nr
    }
    const READ: u64 = 2;
    const RW: u64 = 3;
    const G_CAPS: u64 = ioc(RW, 0, std::mem::size_of::<Caps>());
    const G_LOG_ADDRS: u64 = ioc(READ, 3, std::mem::size_of::<LogAddrs>());
    const S_LOG_ADDRS: u64 = ioc(RW, 4, std::mem::size_of::<LogAddrs>());
    const TRANSMIT: u64 = ioc(RW, 5, std::mem::size_of::<Msg>());
    const G_CONNECTOR_INFO: u64 = ioc(READ, 10, std::mem::size_of::<ConnectorInfo>());

    const CAP_LOG_ADDRS: u32 = 1 << 1;
    const CAP_CONNECTOR_INFO: u32 = 1 << 8;
    const CONNECTOR_TYPE_DRM: u32 = 1;
    const TX_STATUS_OK: u8 = 1;
    const RX_STATUS_OK: u8 = 1;
    const LOG_ADDR_INVALID: u8 = 0xff;
    const UNREGISTERED: u8 = 0xf;
    const TV: u8 = 0;

    const OP_IMAGE_VIEW_ON: u8 = 0x04;
    const OP_STANDBY: u8 = 0x36;
    const OP_GIVE_DEVICE_POWER_STATUS: u8 = 0x8f;
    const OP_REPORT_POWER_STATUS: u8 = 0x90;

    fn ioctl<T>(f: &File, req: u64, arg: &mut T) -> std::io::Result<()> {
        // SAFETY: `arg` is the `#[repr(C)]` struct of the kernel's size for `req` (asserted
        // above), valid and exclusively borrowed for the call.
        let r = unsafe { libc::ioctl(f.as_raw_fd(), req as _, arg as *mut T) };
        if r < 0 {
            Err(std::io::Error::last_os_error())
        } else {
            Ok(())
        }
    }

    fn zeroed<T>() -> T {
        // SAFETY: only used for the plain-integer `#[repr(C)]` structs above, for which all
        // zero bytes are a valid value.
        unsafe { std::mem::zeroed() }
    }

    /// The kernel's CEC adapters under a device folder (`/dev`).
    pub struct LinuxCec {
        dev: PathBuf,
    }

    impl LinuxCec {
        pub fn new(dev: impl Into<PathBuf>) -> LinuxCec {
            LinuxCec { dev: dev.into() }
        }

        fn open(path: &str) -> anyhow::Result<File> {
            std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .open(path)
                .map_err(|e| anyhow::anyhow!("cannot open {path}: {e}"))
        }

        /// The logical address to send from: the adapter's, else a Playback one it takes now,
        /// else Unregistered.
        fn source(f: &File) -> anyhow::Result<u8> {
            let mut la: LogAddrs = zeroed();
            ioctl(f, G_LOG_ADDRS, &mut la)?;
            if la.num_log_addrs > 0 && la.log_addr[0] != LOG_ADDR_INVALID {
                return Ok(la.log_addr[0]);
            }
            let mut caps: Caps = zeroed();
            ioctl(f, G_CAPS, &mut caps)?;
            if caps.capabilities & CAP_LOG_ADDRS == 0 {
                return Ok(UNREGISTERED);
            }
            let mut want: LogAddrs = zeroed();
            want.cec_version = 5; // CEC 1.4
            want.num_log_addrs = 1;
            want.vendor_id = 0xffff_ffff; // none
            want.osd_name[..6].copy_from_slice(b"Vesper");
            want.log_addr_type[0] = 3; // Playback
            want.primary_device_type[0] = 4; // Playback
            want.all_device_types[0] = 0x10; // Playback
            match ioctl(f, S_LOG_ADDRS, &mut want) {
                Ok(()) if want.log_addr[0] != LOG_ADDR_INVALID => Ok(want.log_addr[0]),
                Ok(()) => Ok(UNREGISTERED),
                Err(e) => {
                    tracing::debug!("HDMI-CEC: no logical address ({e}); sending as Unregistered");
                    Ok(UNREGISTERED)
                }
            }
        }

        fn send(path: &str, opcode: u8, reply: Option<u8>) -> anyhow::Result<Msg> {
            let f = Self::open(path)?;
            let from = Self::source(&f)?;
            let mut m: Msg = zeroed();
            m.len = 2;
            m.msg[0] = (from << 4) | TV;
            m.msg[1] = opcode;
            if let Some(r) = reply {
                m.reply = r;
                m.timeout = 1000;
            }
            ioctl(&f, TRANSMIT, &mut m).map_err(|e| anyhow::anyhow!("{e}"))?;
            if m.tx_status & TX_STATUS_OK == 0 {
                anyhow::bail!(
                    "the TV didn't take the message (tx status {:#04x}: no TV, or its CEC is off)",
                    m.tx_status
                );
            }
            if reply.is_some() && m.rx_status & RX_STATUS_OK == 0 {
                anyhow::bail!("the TV didn't answer (rx status {:#04x})", m.rx_status);
            }
            Ok(m)
        }
    }

    /// `Report Power Status`'s value.
    pub fn power_of(status: u8) -> MosaicPowerState {
        match status {
            0 | 2 => MosaicPowerState::On,      // on, standby → on
            1 | 3 => MosaicPowerState::Standby, // standby, on → standby
            _ => MosaicPowerState::Unknown,
        }
    }

    impl super::Cec for LinuxCec {
        fn adapters(&self) -> Vec<CecAdapter> {
            let Ok(rd) = std::fs::read_dir(&self.dev) else {
                return Vec::new();
            };
            let mut out: Vec<CecAdapter> = rd
                .flatten()
                .filter_map(|e| {
                    let name = e.file_name().to_string_lossy().to_string();
                    let n = name.strip_prefix("cec")?;
                    (!n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
                        .then(|| e.path().to_string_lossy().to_string())
                })
                .map(|path| {
                    let connector = Self::open(&path).ok().and_then(|f| {
                        let mut caps: Caps = zeroed();
                        ioctl(&f, G_CAPS, &mut caps).ok()?;
                        if caps.capabilities & CAP_CONNECTOR_INFO == 0 {
                            return None;
                        }
                        let mut ci: ConnectorInfo = zeroed();
                        ioctl(&f, G_CONNECTOR_INFO, &mut ci).ok()?;
                        (ci.kind == CONNECTOR_TYPE_DRM).then_some((ci.raw[0], ci.raw[1]))
                    });
                    CecAdapter { path, connector }
                })
                .collect();
            out.sort_by(|a, b| a.path.cmp(&b.path));
            out
        }

        fn wake(&self, path: &str) -> anyhow::Result<()> {
            Self::send(path, OP_IMAGE_VIEW_ON, None).map(|_| ())
        }

        fn standby(&self, path: &str) -> anyhow::Result<()> {
            Self::send(path, OP_STANDBY, None).map(|_| ())
        }

        fn power_status(&self, path: &str) -> anyhow::Result<MosaicPowerState> {
            let m = Self::send(
                path,
                OP_GIVE_DEVICE_POWER_STATUS,
                Some(OP_REPORT_POWER_STATUS),
            )?;
            if m.len < 3 {
                anyhow::bail!("a short answer");
            }
            Ok(power_of(m.msg[2]))
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use crate::power::Cec;

        #[test]
        fn the_ioctl_numbers_are_the_kernels() {
            // From `linux/cec.h` as built on x86-64.
            assert_eq!(G_CAPS, 0xc04c_6100);
            assert_eq!(G_LOG_ADDRS, 0x805c_6103);
            assert_eq!(S_LOG_ADDRS, 0xc05c_6104);
            assert_eq!(TRANSMIT, 0xc038_6105);
            assert_eq!(G_CONNECTOR_INFO, 0x8044_610a);
        }

        #[test]
        fn power_statuses_read_as_on_or_standby() {
            assert_eq!(power_of(0), MosaicPowerState::On);
            assert_eq!(power_of(2), MosaicPowerState::On);
            assert_eq!(power_of(1), MosaicPowerState::Standby);
            assert_eq!(power_of(3), MosaicPowerState::Standby);
            assert_eq!(power_of(9), MosaicPowerState::Unknown);
        }

        #[test]
        fn adapters_are_the_cec_devices_of_the_folder() {
            let dir = std::env::temp_dir().join(format!("vesper-cec-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            for n in ["cec1", "cec0", "cecx", "video0", "cec"] {
                std::fs::write(dir.join(n), b"").unwrap();
            }
            let a = LinuxCec::new(&dir).adapters();
            let names: Vec<String> = a
                .iter()
                .map(|a| a.path.rsplit('/').next().unwrap().to_string())
                .collect();
            assert_eq!(names, ["cec0", "cec1"]);
            // Plain files answer no ioctl: no connector, and sending fails with a sentence.
            assert!(a.iter().all(|a| a.connector.is_none()));
            assert!(LinuxCec::new(&dir).standby(&a[0].path).is_err());
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
}
