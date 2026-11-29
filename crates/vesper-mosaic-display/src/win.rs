//! Vesper Mosaic Display on Windows (`docs/MOSAIC-DISPLAY-PLAN.md` §2, §10; owner decision 6):
//! the box runs in the session of an account Windows signs in to automatically, started by
//! the scheduled task "Vesper Mosaic Display" at that account's logon
//! (`packaging/windows/vesper-mosaic-display-task.ps1`), and shows its screens as borderless
//! full-screen windows (`displays::WindowDisplays`).
//!
//! - [`KeepAwake`]: while the box runs, Windows doesn't sleep; while a screen is meant to be on,
//!   it doesn't turn the displays off or start the screen saver (the box's display power
//!   hold: with every screen switched off, Windows' own display-off time blanks them; the
//!   window backend can't switch one monitor off).
//! - [`warnings`]: what keeps a Windows box from showing its screens after a restart (no
//!   automatic sign-in, signed in as another account, run in session 0), for `GET state`.
//! - [`attach_console`]: the program is a Windows (GUI) program, so the logon task opens no
//!   console window over the screens; `join` and `leave` run from a console still print there.
//!
//! The decisions are plain functions ([`session_problem`], [`autologon_problem`]), tested on
//! every platform; only the calls into Windows are `cfg(windows)`.

/// The scheduled task that runs the box (the installer's and the Launcher's).
pub const TASK: &str = "Vesper Mosaic Display";

/// The log file in the state folder, as the task passes it (`--log-file`).
pub const LOG_FILE: &str = r"logs\vesper-mosaic-display.log";

/// Why the box's windows wouldn't be seen in Windows session `id`: session 0 holds services
/// and startup tasks, and no one sees its desktop.
pub fn session_problem(id: Option<u32>) -> Option<String> {
    (id == Some(0)).then(|| {
        "Vesper Mosaic Display runs as a service or startup task (Windows session 0), whose \
         windows no one sees: it must run in the display account's session (the scheduled task \
         \"Vesper Mosaic Display\" at that account's sign-in; run its installer again)"
            .to_string()
    })
}

/// What Windows' automatic sign-in says (`HKLM\SOFTWARE\Microsoft\Windows
/// NT\CurrentVersion\Winlogon`): `AutoAdminLogon`, `DefaultUserName`, `DefaultDomainName`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Autologon {
    /// `AutoAdminLogon` (`"1"`: on).
    pub enabled: Option<String>,
    /// `DefaultUserName`.
    pub user: Option<String>,
    /// `DefaultDomainName`.
    pub domain: Option<String>,
}

/// Why the box may stay dark after Windows restarts, if it may: Windows doesn't sign in
/// automatically, or signs in to another account than `me` (`DOMAIN\user` or `user`, the
/// account the box runs as). Never asks for or keeps a password: Windows' own setting does
/// (or Sysinternals Autologon, which keeps it as Windows' secret).
///
/// Names that differ may still be the same account (a Microsoft account signs in
/// automatically as `MicrosoftAccount\name@example.com` and runs as its short profile name; a
/// domain written in full on one side and short on the other): `same_account(name)` says, by
/// the accounts' security identifiers, whether the account named `name` is the box's
/// (`None`: Windows doesn't know the name; then nothing is said). R11 B5-4.
pub fn autologon_problem(
    a: &Autologon,
    me: &str,
    same_account: impl Fn(&str) -> Option<bool>,
) -> Option<String> {
    let on = a.enabled.as_deref().map(str::trim) == Some("1");
    if !on {
        return Some(
            "Windows doesn't sign in automatically: after a restart or a power cut the screens \
             stay dark until someone signs in. Set this PC to sign in to the display account by \
             itself (Windows' own setting, or Sysinternals Autologon)"
                .into(),
        );
    }
    let user = a.user.as_deref().map(str::trim).filter(|u| !u.is_empty())?;
    let (me_domain, me_user) = match me.rsplit_once('\\') {
        Some((d, u)) => (Some(d), u),
        None => (None, me),
    };
    let same_user = user.eq_ignore_ascii_case(me_user);
    // A domain set on both sides must match too (a local account and a domain one can share
    // a name).
    let same_domain = match (
        a.domain.as_deref().map(str::trim).filter(|d| !d.is_empty()),
        me_domain,
    ) {
        (Some(d), Some(m)) => d.eq_ignore_ascii_case(m),
        _ => true,
    };
    if same_user && same_domain {
        return None;
    }
    let named = match a.domain.as_deref().map(str::trim).filter(|d| !d.is_empty()) {
        Some(d) => format!("{d}\\{user}"),
        None => user.to_string(),
    };
    (same_account(&named) == Some(false)).then(|| {
        format!(
            "Windows signs in automatically as {user}, but Vesper Mosaic Display runs for {me}: \
             after a restart the screens stay dark. Run the box's installer again for {user}, or \
             set the automatic sign-in to {me}"
        )
    })
}

/// What keeps this Windows box from showing its screens (none elsewhere).
pub fn warnings() -> Vec<String> {
    #[cfg(windows)]
    {
        let mut w = Vec::new();
        w.extend(session_problem(displays::windows_session()));
        if let Some(me) = sys::account() {
            w.extend(autologon_problem(&sys::autologon(), &me, sys::same_account));
        }
        w
    }
    #[cfg(not(windows))]
    {
        Vec::new()
    }
}

/// What the box asks of Windows' power management: the PC never sleeps while the box runs
/// (it must hear the "on" of a screen switched off), and the displays stay on unless every
/// screen is meant to be off (`power::DisplayHold::release`: Windows' own display-off time
/// then blanks them).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Awake {
    /// No sleep (`ES_SYSTEM_REQUIRED`).
    pub system: bool,
    /// No display-off and no screen saver (`ES_DISPLAY_REQUIRED`, the screen saver off).
    pub displays: bool,
}

/// What the box asks for while some screen is meant to be on (`displays_on`) or none is.
pub fn awake(displays_on: bool) -> Awake {
    Awake {
        system: true,
        displays: displays_on,
    }
}

#[cfg(windows)]
enum Hold {
    Set(bool),
    Stop,
}

/// Keeps Windows awake while the box runs ([`awake`]): the PC never sleeps; the displays stay
/// on and the screen saver off while some screen is meant to be on, and Windows may blank
/// them while every screen is switched off (the box's [`crate::power::DisplayHold`]).
/// `SetThreadExecutionState` holds for the thread that called it, so one thread of its own
/// makes every call; dropped, it lets Windows sleep again and the screen saver come back if
/// it was on. Elsewhere it only notes what was asked (KMS boxes have no screen saver; DPMS is
/// the box's own).
pub struct KeepAwake {
    displays: std::sync::atomic::AtomicBool,
    #[cfg(windows)]
    tx: std::sync::Mutex<std::sync::mpsc::Sender<Hold>>,
    #[cfg(windows)]
    thread: std::sync::Mutex<Option<std::thread::JoinHandle<()>>>,
}

impl KeepAwake {
    /// Starts keeping the PC and its displays awake.
    pub fn start() -> std::sync::Arc<KeepAwake> {
        #[cfg(windows)]
        {
            let (tx, rx) = std::sync::mpsc::channel::<Hold>();
            let thread = std::thread::Builder::new()
                .name("keep-awake".into())
                .spawn(move || {
                    let mut saver_was_on = false;
                    sys::set(awake(true), &mut saver_was_on);
                    while let Ok(Hold::Set(on)) = rx.recv() {
                        sys::set(awake(on), &mut saver_was_on);
                    }
                    sys::let_sleep(saver_was_on);
                })
                .map_err(|e| tracing::warn!("can't keep Windows awake: {e}"))
                .ok();
            std::sync::Arc::new(KeepAwake {
                displays: std::sync::atomic::AtomicBool::new(true),
                tx: std::sync::Mutex::new(tx),
                thread: std::sync::Mutex::new(thread),
            })
        }
        #[cfg(not(windows))]
        {
            std::sync::Arc::new(KeepAwake {
                displays: std::sync::atomic::AtomicBool::new(true),
            })
        }
    }

    /// What is asked now.
    pub fn asked(&self) -> Awake {
        awake(self.displays.load(std::sync::atomic::Ordering::Relaxed))
    }

    fn ask(&self, displays_on: bool) {
        let was = self
            .displays
            .swap(displays_on, std::sync::atomic::Ordering::Relaxed);
        if was == displays_on {
            return;
        }
        tracing::info!(
            "{}",
            if displays_on {
                "displays kept on (a screen is on)"
            } else {
                "every screen is off: Windows may blank the displays"
            }
        );
        #[cfg(windows)]
        {
            let tx = self.tx.lock().unwrap_or_else(|p| p.into_inner());
            let _ = tx.send(Hold::Set(displays_on));
        }
    }
}

impl crate::power::DisplayHold for KeepAwake {
    fn take(&self) {
        self.ask(true);
    }
    fn release(&self) {
        self.ask(false);
    }
}

impl Drop for KeepAwake {
    fn drop(&mut self) {
        #[cfg(windows)]
        {
            let _ = self
                .tx
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .send(Hold::Stop);
            if let Some(t) = self.thread.lock().unwrap_or_else(|p| p.into_inner()).take() {
                let _ = t.join();
            }
        }
    }
}

/// When this program has no console of its own and its output goes nowhere (started from a
/// console window, which a Windows program doesn't get), its output goes to the console of
/// the program that started it, if that has one. Output already sent somewhere (the Launcher
/// reads `join`'s through pipes) stays there. Call first, before any output.
pub fn attach_console() {
    #[cfg(windows)]
    sys::attach_console();
}

#[cfg(windows)]
mod sys {
    use super::Autologon;
    use windows_sys::Win32::Foundation::{
        CloseHandle, GENERIC_READ, GENERIC_WRITE, HANDLE, INVALID_HANDLE_VALUE,
    };
    use windows_sys::Win32::Security::{
        GetLengthSid, GetTokenInformation, LookupAccountNameW, SECURITY_MAX_SID_SIZE, SID_NAME_USE,
        TOKEN_QUERY, TOKEN_USER, TokenUser,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
    };
    use windows_sys::Win32::System::Console::{
        ATTACH_PARENT_PROCESS, AttachConsole, GetStdHandle, STD_ERROR_HANDLE, STD_HANDLE,
        STD_OUTPUT_HANDLE, SetStdHandle,
    };
    use windows_sys::Win32::System::Power::{
        ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED, SetThreadExecutionState,
    };
    use windows_sys::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SPI_GETSCREENSAVEACTIVE, SPI_SETSCREENSAVEACTIVE, SystemParametersInfoW,
    };

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// Asks Windows for `a` (from the hold's own thread). The screen saver is switched off
    /// while the displays are kept on (for the session only: Windows' setting comes back at the
    /// next sign-in) and stays off when they may be blanked (a screen saver locking the session
    /// would hide the box's screens when they come back on); `saver_was_on` notes whether it
    /// was on before the box.
    pub fn set(a: super::Awake, saver_was_on: &mut bool) {
        let mut flags = ES_CONTINUOUS;
        if a.system {
            flags |= ES_SYSTEM_REQUIRED;
        }
        if a.displays {
            flags |= ES_DISPLAY_REQUIRED;
        }
        // SAFETY: plain calls; `on` outlives the call that writes it.
        unsafe {
            if SetThreadExecutionState(flags) == 0 {
                tracing::warn!("Windows didn't take the request to keep the PC awake");
            }
            let mut on: i32 = 0;
            let got =
                SystemParametersInfoW(SPI_GETSCREENSAVEACTIVE, 0, (&mut on as *mut i32).cast(), 0)
                    != 0;
            if got && on != 0 {
                *saver_was_on = true;
                if SystemParametersInfoW(SPI_SETSCREENSAVEACTIVE, 0, std::ptr::null_mut(), 0) == 0 {
                    tracing::warn!("the screen saver couldn't be switched off");
                } else {
                    tracing::info!("screen saver off while the box runs");
                }
            }
        }
    }

    /// Lets Windows sleep and the screen saver start again.
    pub fn let_sleep(saver_was_on: bool) {
        // SAFETY: plain calls.
        unsafe {
            SetThreadExecutionState(ES_CONTINUOUS);
            if saver_was_on {
                SystemParametersInfoW(SPI_SETSCREENSAVEACTIVE, 1, std::ptr::null_mut(), 0);
            }
        }
    }

    fn registry_string(key: &str, value: &str) -> Option<String> {
        let (key, value) = (wide(key), wide(value));
        let mut buf = vec![0u16; 512];
        let mut len = (buf.len() * 2) as u32;
        // SAFETY: the key and value names are NUL-terminated; `buf` holds `len` bytes.
        let r = unsafe {
            RegGetValueW(
                HKEY_LOCAL_MACHINE,
                key.as_ptr(),
                value.as_ptr(),
                RRF_RT_REG_SZ,
                std::ptr::null_mut(),
                buf.as_mut_ptr().cast(),
                &mut len,
            )
        };
        if r != 0 {
            return None;
        }
        let n = (len as usize / 2).min(buf.len());
        let s = String::from_utf16_lossy(&buf[..n]);
        Some(s.trim_end_matches('\0').to_string())
    }

    /// Windows' automatic sign-in settings.
    pub fn autologon() -> Autologon {
        const KEY: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Winlogon";
        Autologon {
            enabled: registry_string(KEY, "AutoAdminLogon"),
            user: registry_string(KEY, "DefaultUserName"),
            domain: registry_string(KEY, "DefaultDomainName"),
        }
    }

    /// Whether the account named `name` is the one this program runs as, by security
    /// identifier (`None`: Windows doesn't know the name, or can't say who this program is).
    pub fn same_account(name: &str) -> Option<bool> {
        Some(sid_of(name)? == own_sid()?)
    }

    /// The security identifier of the account named `name`.
    fn sid_of(name: &str) -> Option<Vec<u8>> {
        let name = wide(name);
        let mut sid = vec![0u8; SECURITY_MAX_SID_SIZE as usize];
        let mut sid_len = sid.len() as u32;
        let mut domain = vec![0u16; 256];
        let mut domain_len = domain.len() as u32;
        let mut kind: SID_NAME_USE = 0;
        // SAFETY: `name` is NUL-terminated; the buffers hold the lengths given.
        let ok = unsafe {
            LookupAccountNameW(
                std::ptr::null(),
                name.as_ptr(),
                sid.as_mut_ptr().cast(),
                &mut sid_len,
                domain.as_mut_ptr(),
                &mut domain_len,
                &mut kind,
            )
        };
        if ok == 0 {
            return None;
        }
        // SAFETY: LookupAccountNameW wrote a valid SID into `sid`.
        let n = unsafe { GetLengthSid(sid.as_mut_ptr().cast()) } as usize;
        sid.truncate(n);
        Some(sid)
    }

    /// The security identifier of the account this program runs as (its process token's).
    fn own_sid() -> Option<Vec<u8>> {
        let mut token: HANDLE = std::ptr::null_mut();
        // SAFETY: plain calls; the pseudo handle needs no closing.
        if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } == 0 {
            return None;
        }
        // u64s: aligned for TOKEN_USER.
        let mut buf = vec![0u64; 64];
        let mut len = 0u32;
        // SAFETY: `buf` holds the length given; the token is closed once.
        let ok = unsafe {
            let ok = GetTokenInformation(
                token,
                TokenUser,
                buf.as_mut_ptr().cast(),
                (buf.len() * 8) as u32,
                &mut len,
            );
            CloseHandle(token);
            ok
        };
        if ok == 0 {
            return None;
        }
        // SAFETY: GetTokenInformation(TokenUser) wrote a TOKEN_USER whose SID points into `buf`.
        unsafe {
            let user = &*(buf.as_ptr() as *const TOKEN_USER);
            let n = GetLengthSid(user.User.Sid) as usize;
            Some(std::slice::from_raw_parts(user.User.Sid as *const u8, n).to_vec())
        }
    }

    /// The account this program runs as (`DOMAIN\user`), from its environment.
    pub fn account() -> Option<String> {
        let user = std::env::var("USERNAME").ok().filter(|u| !u.is_empty())?;
        Some(
            match std::env::var("USERDOMAIN").ok().filter(|d| !d.is_empty()) {
                Some(d) => format!("{d}\\{user}"),
                None => user,
            },
        )
    }

    fn missing(h: HANDLE) -> bool {
        h.is_null() || h == INVALID_HANDLE_VALUE
    }

    pub fn attach_console() {
        let std_handle = |id: STD_HANDLE| {
            // SAFETY: plain call.
            unsafe { GetStdHandle(id) }
        };
        if !missing(std_handle(STD_OUTPUT_HANDLE)) || !missing(std_handle(STD_ERROR_HANDLE)) {
            return;
        }
        // SAFETY: plain calls; `name` is NUL-terminated and outlives CreateFileW.
        unsafe {
            if AttachConsole(ATTACH_PARENT_PROCESS) == 0 {
                return;
            }
            for id in [STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
                if missing(GetStdHandle(id)) {
                    let name = wide("CONOUT$");
                    let h = CreateFileW(
                        name.as_ptr(),
                        GENERIC_READ | GENERIC_WRITE,
                        FILE_SHARE_READ | FILE_SHARE_WRITE,
                        std::ptr::null(),
                        OPEN_EXISTING,
                        0,
                        std::ptr::null_mut(),
                    );
                    if !missing(h) {
                        SetStdHandle(id, h);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn auto(enabled: Option<&str>, user: Option<&str>, domain: Option<&str>) -> Autologon {
        Autologon {
            enabled: enabled.map(Into::into),
            user: user.map(Into::into),
            domain: domain.map(Into::into),
        }
    }

    #[test]
    fn session_zero_is_named() {
        assert!(session_problem(Some(0)).unwrap().contains("session 0"));
        assert_eq!(session_problem(Some(1)), None);
        assert_eq!(session_problem(None), None);
    }

    /// Windows doesn't know the name: the names alone decide.
    fn unknown(_: &str) -> Option<bool> {
        None
    }

    /// Windows says the named account is another one.
    fn another(_: &str) -> Option<bool> {
        Some(false)
    }

    #[test]
    fn no_automatic_sign_in_is_a_warning() {
        let w = autologon_problem(&auto(None, None, None), r"BOX\display", unknown).unwrap();
        assert!(w.contains("doesn't sign in automatically"), "{w}");
        assert!(
            autologon_problem(&auto(Some("0"), Some("display"), None), "display", unknown)
                .is_some()
        );
    }

    #[test]
    fn the_box_account_signed_in_automatically_is_fine() {
        // Case and a domain on one side only don't matter.
        assert_eq!(
            autologon_problem(
                &auto(Some("1"), Some("Display"), Some("BOX")),
                r"box\display",
                another
            ),
            None
        );
        assert_eq!(
            autologon_problem(
                &auto(Some("1"), Some("display"), None),
                r"BOX\display",
                another
            ),
            None
        );
        assert_eq!(
            autologon_problem(
                &auto(Some(" 1 "), Some("display"), Some("BOX")),
                "display",
                another
            ),
            None
        );
        // Automatic sign-in without a name (set some other way): nothing to compare.
        assert_eq!(
            autologon_problem(&auto(Some("1"), None, None), "display", another),
            None
        );
    }

    /// A Microsoft account signs in automatically by its e-mail address and runs as its short
    /// profile name; a domain can be written in full on one side: the same account by its
    /// security identifier is fine (R11 B5-4).
    #[test]
    fn the_same_account_by_another_name_is_fine() {
        let asked = std::cell::RefCell::new(Vec::new());
        let same = |name: &str| {
            asked.borrow_mut().push(name.to_string());
            Some(true)
        };
        let microsoft = auto(
            Some("1"),
            Some("display@example.com"),
            Some("MicrosoftAccount"),
        );
        assert_eq!(autologon_problem(&microsoft, r"BOX\display", same), None);
        let fqdn = auto(Some("1"), Some("display"), Some("church.example.org"));
        assert_eq!(autologon_problem(&fqdn, r"CHURCH\display", same), None);
        assert_eq!(
            *asked.borrow(),
            [
                r"MicrosoftAccount\display@example.com",
                r"church.example.org\display"
            ]
        );
        // A name Windows doesn't know: no warning on a guess.
        assert_eq!(autologon_problem(&microsoft, r"BOX\display", unknown), None);
    }

    #[test]
    fn another_account_signed_in_automatically_is_a_warning() {
        let w = autologon_problem(
            &auto(Some("1"), Some("admin"), Some("BOX")),
            r"BOX\display",
            another,
        )
        .unwrap();
        assert!(w.contains("as admin") && w.contains(r"BOX\display"), "{w}");
        // Same name, other domain.
        assert!(
            autologon_problem(
                &auto(Some("1"), Some("display"), Some("CHURCH")),
                r"BOX\display",
                another
            )
            .is_some()
        );
    }

    /// The PC never sleeps while the box runs; the displays may go off only while every screen
    /// is meant to be off (D10's display power).
    #[test]
    fn the_displays_may_go_off_only_when_every_screen_is() {
        use crate::power::DisplayHold;
        assert_eq!(
            awake(true),
            Awake {
                system: true,
                displays: true
            }
        );
        assert_eq!(
            awake(false),
            Awake {
                system: true,
                displays: false
            }
        );
        let k = KeepAwake::start();
        assert!(k.asked().displays, "on from the start");
        k.release();
        assert_eq!(k.asked(), awake(false));
        k.release();
        k.take();
        assert_eq!(k.asked(), awake(true));
    }

    #[test]
    fn elsewhere_nothing_is_kept_awake_or_warned() {
        let _k = KeepAwake::start();
        if !cfg!(windows) {
            assert!(warnings().is_empty());
        }
        attach_console();
    }
}
