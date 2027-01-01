//! Vesper Launcher's tray app (`docs/LAUNCHER-PLAN.md`): a tray icon in the Launcher's status
//! colour (green: all good, amber: an update or a start under way, red: needs attention, grey:
//! the service isn't answering); its **flyout**, a small borderless window by the icon showing
//! the service's `/tray` page (how this PC stands, an alert, the apps, Open / Check for updates /
//! Check this PC / Quit), hidden when it loses the focus or on Escape; and the Launcher's window,
//! the service's own page (`http://127.0.0.1:5556/`: the setup and the products). The window
//! opens by itself while the machine isn't set up yet.
//!
//! Left-click on the icon opens the flyout (Windows: above the taskbar by the icon). Linux tray
//! icons (AppIndicator) report no clicks, only a menu: there the menu has "Vesper Launcher…"
//! (the flyout, under the top bar by the pointer), "Open Vesper Launcher" and "Quit".
//!
//! The flyout's buttons navigate to `/tray/do/<action>` (`open`, `diagnostics`, `hide`, `quit`,
//! `size?h=`, `open-url?u=`, `launch?p=`); the tray acts on those navigations and stops them, so
//! its pages need no Tauri commands. `launch?p=<product>` (Open, in the flyout and the window)
//! starts an installed app (Oriel, Transept, Cantor | Live) in the person's session, which the
//! service can't: the program the service's overview names for it (`programs`, never one from
//! the link), and only when that is the program the app's installer puts in place (its Program
//! Files folder; `/usr/bin/<app>` on Linux: [`launch_target`]), and says how it went to the service (`POST /launcher/v1/products/{p}/opened`). The
//! apps are single-instance: one already running comes to the front (the tray first lets it take
//! the foreground on Windows). While the flyout or the window is showing, the tray tells their
//! pages which apps are open in this session ([`tell_open_apps`]: every two seconds, when either
//! is shown and after a Launch or Open), from a process list read in-process (Linux: `/proc`;
//! Windows: the process snapshot, this Windows session's only) matched against the apps' own
//! programs; the pages then say "Open" for those and their button opens the window. `open-url`
//! (Site settings, from the flyout or the window) opens the site's settings on the desktop with
//! the system's opener: the service runs as SYSTEM/root and can't, so the tray, in the person's
//! session, does. It opens only `vesper-site-manager://open` links and the server's own copy of
//! that app (`http(s)://<server>:<port>/admin/`), at the server on this PC or the site's server this PC is joined to ([`open_target`]). The
//! window's page is loaded with `?in=tray` so that it sends its links here.
//!
//! An app's update that waits until the app is closed (Windows: `needsClose`, the overview's
//! `status.products[].waiting`): the tray brings its window to the front, whose page asks
//! "Vesper Oriel is open. Close it and update now?" ([`to_ask`]; not when the app asks itself,
//! nor after "Later"). "Close and update" there tells the service and navigates to
//! `/tray/do/close-app?p=<product>`: the tray asks the app to close as a person would (its
//! windows get the close message, so it can save; the service ends what is left after a short
//! while). Once updated, the service lists the app in `reopen` and the tray opens it again
//! ([`launch_product`]).
//!
//! **Vesper Camera** ([`camera`]): while its switch in the window is on, the tray runs the webcam's
//! program in the person's session, and ends it with the switch or with itself.
//!
//! It talks only to the local Launcher service (loopback), as a program on the machine: it
//! asks `GET /launcher/v1/overview` every two seconds. The page in the window is the
//! service's, same-origin with its API; it gets no Tauri commands.
//!
//! Started by hand (the Start Menu entry, or the installer's last step) it opens its window at
//! once, showing "Waiting for the Vesper Launcher service" until the service answers; started
//! at sign-in (`--autostart`) it stays an icon unless the machine isn't set up yet, and it quits
//! at once when the Launcher's setting "Show the Launcher's icon when someone signs in" is off
//! (`settings.trayAtLogin`; the autostart entry itself stays installed) and Vesper Camera isn't on
//! (the camera needs the tray). One per
//! user: starting it again opens the running one's window. What goes wrong is written to
//! `tray.log` (Windows: `%LOCALAPPDATA%\Vesper Launcher\`; elsewhere `$XDG_STATE_HOME` or
//! `~/.local/state/vesper-launcher/`), since a windowed program has no console.

// Prevents an extra console window on Windows in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;

use std::sync::Mutex;
use std::time::Instant;

mod camera;

use tauri::image::Image;
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{
    AppHandle, LogicalSize, Manager, PhysicalPosition, Url, WebviewUrl, WebviewWindowBuilder,
    WindowEvent,
};

/// The flyout's width (logical pixels; the design's).
const FLY_W: f64 = 330.0;

/// Where the flyout is anchored and when it was last hidden.
struct Fly {
    /// Physical `(x, y, above)`: its left edge; its bottom edge when `above` (Windows: above the
    /// taskbar), else its top edge.
    anchor: Option<(f64, f64, bool)>,
    /// Its height in logical pixels, as its page last said.
    height: f64,
    /// When it last lost the focus (a click on the icon that hid it doesn't open it again).
    hidden_at: Option<Instant>,
}

/// Where the tray writes what goes wrong (a windowed program has no console).
fn log_path() -> Option<std::path::PathBuf> {
    let dir = if cfg!(windows) {
        std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("Vesper Launcher")
    } else if let Some(s) = std::env::var_os("XDG_STATE_HOME") {
        std::path::PathBuf::from(s).join("vesper-launcher")
    } else {
        std::path::PathBuf::from(std::env::var_os("HOME")?).join(".local/state/vesper-launcher")
    };
    std::fs::create_dir_all(&dir).ok()?;
    Some(dir.join("tray.log"))
}

/// One line in `tray.log` (kept under 1 MB: started again when larger).
fn log(line: &str) {
    let Some(p) = log_path() else { return };
    if std::fs::metadata(&p).is_ok_and(|m| m.len() > 1 << 20) {
        let _ = std::fs::remove_file(&p);
    }
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&p)
    {
        let _ = writeln!(f, "[unix {secs}] {line}");
    }
}

/// The Launcher service's local API (`VESPER_LAUNCHER_API` overrides it, for tests).
fn api_addr() -> SocketAddr {
    std::env::var("VESPER_LAUNCHER_API")
        .ok()
        .and_then(|a| a.parse().ok())
        .unwrap_or_else(|| "127.0.0.1:5556".parse().expect("an address"))
}

/// `GET /launcher/v1/overview` from the service. `None`: it isn't answering.
fn overview(addr: SocketAddr) -> Option<serde_json::Value> {
    get_json(addr, "/launcher/v1/overview")
}

/// `GET path` from the service, as a program on this machine (no browser headers). `None`: it
/// isn't answering, or not with `200` and JSON.
fn get_json(addr: SocketAddr, path: &str) -> Option<serde_json::Value> {
    let mut s = TcpStream::connect_timeout(&addr, Duration::from_secs(2)).ok()?;
    s.set_read_timeout(Some(Duration::from_secs(5))).ok()?;
    write!(
        s,
        "GET {path} HTTP/1.0\r\nHost: {addr}\r\nUser-Agent: vesper-launcher-tray\r\n\r\n"
    )
    .ok()?;
    let mut b = Vec::new();
    s.read_to_end(&mut b).ok()?;
    let t = String::from_utf8_lossy(&b);
    let (head, body) = t.split_once("\r\n\r\n")?;
    head.split_whitespace()
        .nth(1)
        .filter(|c| *c == "200")
        .and_then(|_| serde_json::from_str(body).ok())
}

/// `POST path` with a JSON `body` to the service, as a program on this machine: whether it
/// answered 2xx.
fn post_json(addr: SocketAddr, path: &str, body: &str) -> bool {
    let Ok(mut s) = TcpStream::connect_timeout(&addr, Duration::from_secs(2)) else {
        return false;
    };
    let _ = s.set_read_timeout(Some(Duration::from_secs(5)));
    if write!(
        s,
        "POST {path} HTTP/1.0\r\nHost: {addr}\r\nUser-Agent: vesper-launcher-tray\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    )
    .is_err()
    {
        return false;
    }
    let mut b = Vec::new();
    let _ = s.read_to_end(&mut b);
    String::from_utf8_lossy(&b)
        .split_whitespace()
        .nth(1)
        .is_some_and(|c| c.starts_with('2'))
}

/// Where `product`'s installer puts its program (`windows`: under `program_files`, the 64-bit
/// Program Files folder, in the app's own folder; Linux: `/usr/bin`), for the apps the tray
/// opens: Vesper Oriel, Vesper Site Manager, Vesper Transept, Vesper Cantor | Live. `None`: no app the tray knows.
fn known_program_in(
    product: &str,
    windows: bool,
    program_files: &std::path::Path,
) -> Option<std::path::PathBuf> {
    // (Cantor | Live's installer keeps the product name "Vesper Cantor".)
    let folder = match product {
        "vesper-oriel" => "Vesper Oriel",
        "vesper-site-manager" => "Vesper Site Manager",
        "vesper-transept" => "Vesper Transept",
        "vesper-cantor" => "Vesper Cantor",
        _ => return None,
    };
    Some(if windows {
        program_files.join(folder).join(format!("{product}.exe"))
    } else {
        std::path::PathBuf::from("/usr/bin").join(product)
    })
}

/// This PC's 64-bit Program Files folder (Windows).
fn program_files() -> std::path::PathBuf {
    std::env::var_os("ProgramW6432")
        .or_else(|| std::env::var_os("ProgramFiles"))
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from(r"C:\Program Files"))
}

/// [`known_program_in`] on this PC.
fn known_program(product: &str) -> Option<std::path::PathBuf> {
    known_program_in(product, cfg!(windows), &program_files())
}

/// Whether `a` and `b` name the same program file (`windows`: case and `/` or `\` aside).
fn same_program(a: &std::path::Path, b: &std::path::Path, windows: bool) -> bool {
    if windows {
        let norm = |p: &std::path::Path| p.to_string_lossy().replace('/', "\\").to_lowercase();
        norm(a) == norm(b)
    } else {
        a == b
    }
}

/// The apps the tray opens and tells apart as open ([`known_program_in`]).
const APPS: [&str; 4] = [
    "vesper-oriel",
    "vesper-site-manager",
    "vesper-transept",
    "vesper-cantor",
];

/// Which of the apps are open: those whose own program ([`known_program_in`]: the installer's,
/// never another copy of it) is among `running` (the programs running in this session).
fn open_apps_in(
    running: &[std::path::PathBuf],
    windows: bool,
    program_files: &std::path::Path,
) -> Vec<&'static str> {
    APPS.into_iter()
        .filter(|app| {
            known_program_in(app, windows, program_files)
                .is_some_and(|known| running.iter().any(|r| same_program(r, &known, windows)))
        })
        .collect()
}

/// A program's path as `/proc/<pid>/exe` names it: a program file replaced while it runs (an
/// update) reads "<path> (deleted)", and is still that app.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn live_path(link: std::path::PathBuf) -> std::path::PathBuf {
    match link.to_str().and_then(|s| s.strip_suffix(" (deleted)")) {
        Some(s) => std::path::PathBuf::from(s),
        None => link,
    }
}

/// The programs running in this person's session whose file name is one of `names` (Linux:
/// this user's, the only ones whose program `/proc` shows; no other process is started).
#[cfg(target_os = "linux")]
fn session_programs(names: &[std::ffi::OsString]) -> Vec<std::path::PathBuf> {
    let Ok(dir) = std::fs::read_dir("/proc") else {
        return Vec::new();
    };
    dir.flatten()
        .filter(|e| {
            e.file_name()
                .to_str()
                .is_some_and(|n| n.bytes().all(|b| b.is_ascii_digit()))
        })
        .filter_map(|e| std::fs::read_link(e.path().join("exe")).ok())
        .map(live_path)
        .filter(|p| p.file_name().is_some_and(|n| names.iter().any(|x| x == n)))
        .collect()
}

/// The programs running in this person's session (Windows: the process list's, in this
/// Windows session) whose file name is one of `names` (case aside), read in-process.
#[cfg(windows)]
fn session_programs(names: &[std::ffi::OsString]) -> Vec<std::path::PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };
    use windows_sys::Win32::System::RemoteDesktop::ProcessIdToSessionId;
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcessId, OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
        PROCESS_QUERY_LIMITED_INFORMATION,
    };
    let names: Vec<String> = names
        .iter()
        .map(|n| n.to_string_lossy().to_lowercase())
        .collect();
    let mut found = Vec::new();
    // SAFETY: plain Win32 calls with owned buffers of the sizes passed; every handle opened
    // here is closed here.
    unsafe {
        let mut mine = 0u32;
        if ProcessIdToSessionId(GetCurrentProcessId(), &mut mine) == 0 {
            return found;
        }
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE || snap.is_null() {
            return found;
        }
        let mut e: PROCESSENTRY32W = std::mem::zeroed();
        e.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut more = Process32FirstW(snap, &mut e) != 0;
        while more {
            let len = e
                .szExeFile
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(e.szExeFile.len());
            let exe = String::from_utf16_lossy(&e.szExeFile[..len]).to_lowercase();
            let mut session = u32::MAX;
            if names.contains(&exe)
                && ProcessIdToSessionId(e.th32ProcessID, &mut session) != 0
                && session == mine
            {
                let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, e.th32ProcessID);
                if !h.is_null() {
                    let mut buf = [0u16; 1024];
                    let mut size = buf.len() as u32;
                    if QueryFullProcessImageNameW(
                        h,
                        PROCESS_NAME_WIN32,
                        buf.as_mut_ptr(),
                        &mut size,
                    ) != 0
                    {
                        found.push(std::path::PathBuf::from(std::ffi::OsString::from_wide(
                            &buf[..size as usize],
                        )));
                    }
                    CloseHandle(h);
                }
            }
            more = Process32NextW(snap, &mut e) != 0;
        }
        CloseHandle(snap);
    }
    found
}

#[cfg(not(any(windows, target_os = "linux")))]
fn session_programs(_names: &[std::ffi::OsString]) -> Vec<std::path::PathBuf> {
    Vec::new()
}

/// The apps open in this session ([`open_apps_in`] over [`session_programs`]).
fn open_apps() -> Vec<&'static str> {
    let names: Vec<std::ffi::OsString> = APPS
        .iter()
        .filter_map(|a| known_program(a)?.file_name().map(|n| n.to_os_string()))
        .collect();
    open_apps_in(&session_programs(&names), cfg!(windows), &program_files())
}

/// Whether a window is showing (not hidden, not minimised).
fn showing(w: &tauri::WebviewWindow) -> bool {
    w.is_visible().unwrap_or(false) && !w.is_minimized().unwrap_or(false)
}

/// Tells the pages which apps are open in this session (their state reads "Open" and their
/// button "Open": `window.vesperOpenApps` and the event `vesper-open-apps`), while the flyout
/// or the window is showing (`always`: also when not, right after it was asked to show). The
/// list is read in-process ([`open_apps`]); nothing is started for it.
fn tell_open_apps(app: &AppHandle, always: bool) {
    let windows: Vec<_> = ["flyout", "main"]
        .into_iter()
        .filter_map(|l| app.get_webview_window(l))
        .collect();
    if !always && !windows.iter().any(showing) {
        return;
    }
    let list = serde_json::to_string(&open_apps()).unwrap_or_else(|_| "[]".into());
    let js = format!(
        "window.vesperOpenApps={list};window.dispatchEvent(new CustomEvent('vesper-open-apps',{{detail:{list}}}));"
    );
    for w in windows {
        let _ = w.eval(&js);
    }
}

/// Lets an app already open bring its window to the front when it is opened again (Windows
/// gives the foreground only to a program the person is using, or one it allows; the apps are
/// single-instance: a second start hands over to the open one, which comes to the front).
fn let_apps_come_forward() {
    #[cfg(windows)]
    // SAFETY: a plain Win32 call without pointers.
    unsafe {
        windows_sys::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(
            windows_sys::Win32::UI::WindowsAndMessaging::ASFW_ANY,
        );
    }
}

/// The program to start for `product`'s Open (and its reopening after an update), from the
/// service's overview (`programs`, only installed apps whose program is there), or why not in
/// plain words. Only the program the app's installer puts in place ([`known_program`]) is
/// started: an answer on the service's port naming any other file is refused.
fn launch_target(
    overview: Option<&serde_json::Value>,
    product: &str,
) -> Result<std::path::PathBuf, String> {
    let Some(o) = overview else {
        return Err("the Vesper Launcher service isn't answering".into());
    };
    let ok_id = !product.is_empty()
        && product
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    let program = o["programs"][product].as_str().filter(|_| ok_id);
    let Some(program) = program else {
        return Err("it isn't installed on this PC".into());
    };
    let path = std::path::PathBuf::from(program);
    if !path.is_absolute() {
        return Err(format!("its program {program} isn't a full path"));
    }
    let Some(known) = known_program(product) else {
        return Err(format!("{product} isn't an app the tray opens"));
    };
    if !same_program(&path, &known, cfg!(windows)) {
        return Err(format!(
            "refused to start {program}: the tray starts only {}",
            known.display()
        ));
    }
    Ok(known)
}

/// The `p` of a `/tray/do/…?p=<product>` navigation.
fn product_of(action: &Url) -> Option<String> {
    action
        .query_pairs()
        .find(|(k, _)| k == "p")
        .map(|(_, v)| v.into_owned())
}

/// `/tray/do/launch?p=<product>`: [`launch_product`].
fn launch(action: &Url) {
    if let Some(product) = product_of(action) {
        launch_product(&product);
    }
}

/// Starts the app in this session and tells the service how it went (it shows a failure on the
/// app's row).
fn launch_product(product: &str) {
    let addr = api_addr();
    let problem = launch_target(overview(addr).as_ref(), product).and_then(|exe| {
        let mut c = std::process::Command::new(&exe);
        if let Some(dir) = exe.parent() {
            c.current_dir(dir);
        }
        let mut child = c
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .map_err(|e| format!("it didn't start: {e}"))?;
        // An app that stops at once with an error didn't open (one already running passes
        // the request to it and ends with 0).
        let until = Instant::now() + Duration::from_secs(3);
        loop {
            match child.try_wait() {
                Ok(Some(st)) if !st.success() => {
                    return Err(format!("it closed as it started ({st})"));
                }
                Ok(Some(_)) => return Ok(()),
                Ok(None) if Instant::now() < until => {
                    std::thread::sleep(Duration::from_millis(200));
                }
                _ => break,
            }
        }
        // (Waited for so that it leaves no zombie behind.)
        std::thread::spawn(move || {
            let _ = child.wait();
        });
        Ok(())
    });
    let problem = problem.err();
    if let Some(p) = &problem {
        log(&format!("couldn't open {product}: {p}"));
    }
    let body = serde_json::json!({ "problem": problem }).to_string();
    let path: String = format!(
        "/launcher/v1/products/{}/opened",
        product
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
            .collect::<String>()
    );
    if !post_json(addr, &path, &body) {
        log(&format!(
            "couldn't tell the service how opening {product} went"
        ));
    }
}

/// The apps whose waiting update the window asks about, from the service's overview
/// (`(product, version)`): waiting, not put off ("Later"), not closing already, and not asked by
/// the app itself.
fn to_ask(o: &serde_json::Value) -> Vec<(String, String)> {
    o["status"]["products"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|p| {
            let w = &p["waiting"];
            let quiet = ["later", "closing", "asking"]
                .iter()
                .any(|k| w[*k].as_bool() == Some(true));
            let item = (
                p["product"].as_str()?.to_string(),
                w["to"].as_str()?.to_string(),
            );
            (!quiet).then_some(item)
        })
        .collect()
}

/// How long a waiting update waits before the tray asks (the app may ask itself first).
const ASK_AFTER: Duration = Duration::from_secs(8);

/// The program file's name of `product`, from the service's overview (`programs`).
fn program_name(o: &serde_json::Value, product: &str) -> Option<String> {
    let exe = launch_target(Some(o), product).ok()?;
    Some(exe.file_name()?.to_string_lossy().into_owned())
}

/// `/tray/do/close-app?p=<product>` ("Close and update"): asks the app to close as a person
/// would (Windows: its windows get the close message; `taskkill` without `/F`), so it can save.
/// The service ends what is left of it after a short while.
fn close_app(action: &Url) {
    let Some(product) = product_of(action) else {
        return;
    };
    let Some(name) = overview(api_addr()).and_then(|o| program_name(&o, &product)) else {
        log(&format!(
            "couldn't close {product}: the service doesn't name its program"
        ));
        return;
    };
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW.
        let r = std::process::Command::new("taskkill")
            .args(["/IM", &name])
            .creation_flags(0x0800_0000)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
        if let Err(e) = r {
            log(&format!("couldn't ask {name} to close: {e}"));
        }
    }
    #[cfg(not(windows))]
    log(&format!(
        "not closing {name}: an app's update waits for it to close on Windows only"
    ));
}

/// Whether the tray stays when started at sign-in, from the service's overview: not when its
/// setting `trayAtLogin` is off, unless Vesper Camera is on (`camera`: the service's answer), which
/// runs from here; when the service doesn't answer, it stays (and shows grey).
fn wanted_at_sign_in(
    overview: Option<&serde_json::Value>,
    camera: Option<&serde_json::Value>,
) -> bool {
    overview.is_none_or(|o| o["settings"]["trayAtLogin"].as_bool() != Some(false))
        || camera.is_some_and(|c| c["on"].as_bool() == Some(true))
}

/// [`wanted_at_sign_in`], asking the service for up to 10 s (it may be starting too).
fn wanted_now(addr: SocketAddr) -> bool {
    let until = Instant::now() + Duration::from_secs(10);
    loop {
        let o = overview(addr);
        if o.is_some() || Instant::now() >= until {
            let camera = o
                .as_ref()
                .and_then(|_| get_json(addr, "/launcher/v1/camera"));
            return wanted_at_sign_in(o.as_ref(), camera.as_ref());
        }
        std::thread::sleep(Duration::from_secs(1));
    }
}

/// The tray icon: the Launcher's, with a dot in the status colour in its corner.
fn dot(light: &str) -> Image<'static> {
    let (r, g, b): (u8, u8, u8) = match light {
        "ok" => (0x5f, 0xcb, 0x82),
        "updating" => (0xf5, 0xa5, 0x24),
        "attention" => (0xf0, 0x6b, 0x6b),
        _ => (0x6a, 0x6e, 0x78),
    };
    let icon = tauri::include_image!("icons/32x32.png");
    let n = icon.width() as usize;
    let mut rgba = icon.rgba().to_vec();
    // The dot, with a dark ring that sets it off from the icon.
    let (c, radius) = (n as f32 - 8.5, 6.5);
    for (i, px) in rgba.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let d = ((i % n) as f32 - c).hypot((i / n) as f32 - c);
        for (radius, colour) in [(radius + 2.0, (0x12, 0x10, 0x18)), (radius, (r, g, b))] {
            // (Anti-aliased edges.)
            let a = (radius + 0.5 - d).clamp(0.0, 1.0);
            for (have, want) in px.iter_mut().zip([colour.0, colour.1, colour.2, 0xff]) {
                *have = (f32::from(*have) * (1.0 - a) + f32::from(want) * a).round() as u8;
            }
        }
    }
    Image::new_owned(rgba, icon.width(), icon.height())
}

fn tooltip(light: &str) -> &'static str {
    match light {
        "ok" => "Vesper Launcher: all good",
        "updating" => "Vesper Launcher: working…",
        "attention" => "Vesper Launcher: needs attention",
        _ => "Vesper Launcher: the service isn't answering",
    }
}

/// The site's server this PC is joined to, from the service's overview: `(host, port)` of its
/// channel's server, else of the joined server (`None`: not in a site, or waiting to join).
fn site_server(o: &serde_json::Value) -> Option<(String, u16)> {
    if o["setup"]["join"]["state"].as_str() != Some("joined") {
        return None;
    }
    let s = o["channel"]["server"]
        .as_str()
        .or(o["setup"]["join"]["server"].as_str())?
        .trim();
    let url = if s.contains("://") {
        Url::parse(s)
    } else {
        Url::parse(&format!("http://{s}"))
    }
    .ok()?;
    Some((
        url.host_str()?.to_string(),
        url.port().unwrap_or(SERVER_PORT),
    ))
}

/// The Vesper server's port (this PC's server).
const SERVER_PORT: u16 = 5555;

/// Whether `host:port` is the server on this PC or the site's server (`site`).
fn is_site_server(host: &str, port: u16, site: Option<&(String, u16)>) -> bool {
    let host = host.trim_start_matches('[').trim_end_matches(']');
    let local = matches!(host, "127.0.0.1" | "localhost" | "::1") && port == SERVER_PORT;
    let theirs = site.is_some_and(|(h, p)| {
        h.trim_start_matches('[')
            .trim_end_matches(']')
            .eq_ignore_ascii_case(host)
            && *p == port
    });
    local || theirs
}

/// What `/tray/do/open-url?u=<link>` may open (`site`: the site's server, [`site_server`]):
/// Vesper Site Manager's `vesper-site-manager://open` (its `?server=`, when given, the server on
/// this PC or the site's), or Vesper Site Manager in the browser, from the server on this PC or the
/// site's (`http(s)://<server>:<port>/admin/`), or Google's sign-in page (a restore from Google
/// Drive: `https://accounts.google.com/o/oauth2/…`). Nothing else: no other scheme, host, port, path
/// or user name. `None`: refused.
fn open_target(link: &str, site: Option<&(String, u16)>) -> Option<Url> {
    let url = Url::parse(link).ok()?;
    if !url.username().is_empty() || url.password().is_some() {
        return None;
    }
    match url.scheme() {
        "vesper-site-manager" => {
            let page = url.host_str()?;
            if page != "open" || !matches!(url.path(), "" | "/") {
                return None;
            }
            for (k, v) in url.query_pairs() {
                if k != "server" {
                    return None;
                }
                let (host, port) = match v.rsplit_once(':') {
                    Some((h, p)) => (h, p.parse::<u16>().ok()?),
                    None => (v.as_ref(), SERVER_PORT),
                };
                if !is_site_server(host, port, site) {
                    return None;
                }
            }
            Some(url)
        }
        "https" if url.host_str() == Some("accounts.google.com") => {
            (url.port().is_none() && url.path().starts_with("/o/oauth2/")).then_some(url)
        }
        "http" | "https" => {
            let host = url.host_str()?;
            let port = url.port_or_known_default()?;
            (url.path() == "/admin/" && url.query().is_none() && is_site_server(host, port, site))
                .then_some(url)
        }
        _ => None,
    }
}

/// Opens `url` on the desktop with the system's opener (the browser, or the app its scheme is
/// registered to): `xdg-open`; on Windows the shell's URL handler (no command line in between).
fn open_on_desktop(url: &Url) {
    #[cfg(windows)]
    let child = std::process::Command::new("rundll32.exe")
        .arg("url.dll,FileProtocolHandler")
        .arg(url.as_str())
        .spawn();
    #[cfg(not(windows))]
    let child = std::process::Command::new("xdg-open")
        .arg(url.as_str())
        .spawn();
    match child {
        // (Waited for so that it leaves no zombie behind.)
        Ok(mut c) => {
            std::thread::spawn(move || {
                let _ = c.wait();
            });
        }
        Err(e) => log(&format!("couldn't open {url}: {e}")),
    }
}

/// `/tray/do/open-url?u=…`: opens the link when [`open_target`] allows it (the site's server
/// asked from the service now), else writes why not to the log.
fn open_url(action: &Url) {
    let Some(link) = action
        .query_pairs()
        .find(|(k, _)| k == "u")
        .map(|(_, v)| v.into_owned())
    else {
        return;
    };
    let site = overview(api_addr()).as_ref().and_then(site_server);
    match open_target(&link, site.as_ref()) {
        Some(url) => open_on_desktop(&url),
        None => log(&format!(
            "refused to open {link:?}: not this PC's or the site's server"
        )),
    }
}

/// Whether `url` is the Launcher service's own page (the tray acts only on those).
fn from_service(url: &Url) -> bool {
    let addr = api_addr();
    url.scheme() == "http"
        && url.host_str() == Some(&addr.ip().to_string())
        && url.port_or_known_default() == Some(addr.port())
}

/// Opens the window on the Launcher's diagnostics page (IDN's network checks in plain language, "Copy
/// report").
fn diagnostics(app: &AppHandle) {
    let url = format!("http://{}/?in=tray#diagnostics", api_addr()).parse::<tauri::Url>();
    if let (Some(w), Ok(url)) = (app.get_webview_window("main"), url) {
        let _ = w.navigate(url);
    }
    show(app);
}

fn show(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
        let app = app.clone();
        std::thread::spawn(move || tell_open_apps(&app, true));
    }
}

/// Places the flyout by the tray icon (`rect`: the icon's, physical) or, without one, by the
/// pointer: above it when the icon is in the lower half of its screen (a taskbar), below it
/// otherwise (a top bar).
fn place_flyout(app: &AppHandle, rect: Option<tauri::Rect>) {
    let Some(w) = app.get_webview_window("flyout") else {
        return;
    };
    let (cx, top, bottom) = match rect {
        Some(r) => {
            let scale = w.scale_factor().unwrap_or(1.0);
            let p = r.position.to_physical::<f64>(scale);
            let s = r.size.to_physical::<f64>(scale);
            (p.x + s.width / 2.0, p.y, p.y + s.height)
        }
        None => match app.cursor_position() {
            Ok(p) => (p.x, p.y, p.y),
            Err(_) => (0.0, 0.0, 0.0),
        },
    };
    let Some(m) = app
        .monitor_from_point(cx, top)
        .ok()
        .flatten()
        .or_else(|| app.primary_monitor().ok().flatten())
    else {
        return;
    };
    let scale = m.scale_factor();
    let (mx, my) = (m.position().x as f64, m.position().y as f64);
    let (mw, mh) = (m.size().width as f64, m.size().height as f64);
    let width = FLY_W * scale;
    let gap = 8.0 * scale;
    let x = (cx - width / 2.0).clamp(mx + gap, (mx + mw - width - gap).max(mx));
    let above = top > my + mh / 2.0;
    // Without the icon's place (Linux): under the top bar (its height isn't known: 36 px).
    let y = if above {
        top - gap
    } else if rect.is_some() {
        bottom + gap
    } else {
        my + 36.0 * scale
    };
    let state = app.state::<Mutex<Fly>>();
    let mut fly = state.lock().expect("the flyout's state");
    fly.anchor = Some((x, y, above));
    let h = fly.height;
    drop(fly);
    move_flyout(&w, (x, y, above), h);
}

fn move_flyout(w: &tauri::WebviewWindow, (x, y, above): (f64, f64, bool), height: f64) {
    let scale = w.scale_factor().unwrap_or(1.0);
    let _ = w.set_size(LogicalSize::new(FLY_W, height));
    let top = if above { y - height * scale } else { y };
    let _ = w.set_position(PhysicalPosition::new(x.round() as i32, top.round() as i32));
}

/// Opens the flyout by the icon, or hides it when it is open (or was just hidden by this
/// same click taking the focus away).
fn toggle_flyout(app: &AppHandle, rect: Option<tauri::Rect>) {
    let Some(w) = app.get_webview_window("flyout") else {
        return;
    };
    let just_hidden = app
        .state::<Mutex<Fly>>()
        .lock()
        .expect("the flyout's state")
        .hidden_at
        .is_some_and(|t| t.elapsed() < Duration::from_millis(300));
    if w.is_visible().unwrap_or(false) || just_hidden {
        let _ = w.hide();
        return;
    }
    place_flyout(app, rect);
    let _ = w.show();
    let _ = w.set_focus();
    let app = app.clone();
    std::thread::spawn(move || tell_open_apps(&app, true));
}

/// What a flyout button asked for (`/tray/do/<action>`).
fn flyout_action(app: &AppHandle, url: &Url) {
    let Some(action) = url.path().strip_prefix("/tray/do/") else {
        return;
    };
    let hide = || {
        if let Some(w) = app.get_webview_window("flyout") {
            let _ = w.hide();
        }
    };
    match action {
        "open" => {
            hide();
            show(app);
        }
        "diagnostics" => {
            hide();
            diagnostics(app);
        }
        "hide" => hide(),
        "open-url" => {
            hide();
            open_url(url);
        }
        "launch" => {
            // (While the flyout still has the focus.)
            let_apps_come_forward();
            hide();
            launch(url);
            tell_open_apps(app, false);
        }
        "quit" => app.exit(0),
        "size" => {
            let h = url
                .query_pairs()
                .find(|(k, _)| k == "h")
                .and_then(|(_, v)| v.parse::<f64>().ok())
                .unwrap_or(400.0)
                .clamp(120.0, 720.0);
            let anchor = {
                let state = app.state::<Mutex<Fly>>();
                let mut fly = state.lock().expect("the flyout's state");
                fly.height = h;
                fly.anchor
            };
            if let (Some(w), Some(a)) = (app.get_webview_window("flyout"), anchor) {
                move_flyout(&w, a, h);
            } else if let Some(w) = app.get_webview_window("flyout") {
                let _ = w.set_size(LogicalSize::new(FLY_W, h));
            }
        }
        other => log(&format!("the flyout asked for {other:?}")),
    }
}

/// Follows the service: the tray's colour; the window and the flyout show the service's pages
/// once it answers (and the window opens by itself on the first run).
fn watch(app: AppHandle) {
    let addr = api_addr();
    // (`?in=tray`: the page sends its links to other apps here, `/tray/do/open-url`.)
    let page: tauri::Url = format!("http://{addr}/?in=tray").parse().expect("a URL");
    let tray_page: tauri::Url = format!("http://{addr}/tray").parse().expect("a URL");
    let mut last_light = String::new();
    let mut on_page = false;
    let mut fly_on_page = false;
    let mut opened = false;
    // Waiting updates: when each was first seen to ask about, and those asked about.
    let mut waiting_seen: std::collections::HashMap<(String, String), Instant> =
        std::collections::HashMap::new();
    let mut asked: std::collections::HashSet<(String, String)> = std::collections::HashSet::new();
    // Apps opened again after their update, and when.
    let mut reopened: std::collections::HashMap<String, Instant> = std::collections::HashMap::new();
    loop {
        let o = overview(addr);
        let light = o
            .as_ref()
            .and_then(|o| o["light"].as_str())
            .unwrap_or("off")
            .to_string();
        if light != last_light {
            if let Some(t) = app.tray_by_id("main") {
                let _ = t.set_icon(Some(dot(&light)));
                let _ = t.set_tooltip(Some(tooltip(&light)));
            }
            last_light = light;
        }
        if let (Some(o), Some(w)) = (&o, app.get_webview_window("main")) {
            if !on_page {
                on_page = w.navigate(page.clone()).is_ok();
            }
            if !fly_on_page {
                if let Some(f) = app.get_webview_window("flyout") {
                    fly_on_page = f.navigate(tray_page.clone()).is_ok();
                }
            }
            if !opened && o["setup"]["firstRun"].as_bool() == Some(true) {
                opened = true;
                show(&app);
            }
            // An app's update waits until it is closed: the window asks (once per update; again
            // when it is started again after "Later").
            let ask = to_ask(o);
            waiting_seen.retain(|k, _| ask.contains(k));
            asked.retain(|k| ask.contains(k));
            for k in ask {
                let since = *waiting_seen.entry(k.clone()).or_insert_with(Instant::now);
                if since.elapsed() >= ASK_AFTER && asked.insert(k.clone()) {
                    log(&format!(
                        "asking to close {} for its update to {}",
                        k.0, k.1
                    ));
                    if on_page {
                        show(&app);
                    }
                }
            }
            // Updated after "Close and update": opened again.
            reopened.retain(|_, t| t.elapsed() < Duration::from_secs(60));
            for p in o["reopen"].as_array().into_iter().flatten() {
                let Some(p) = p.as_str().map(str::to_string) else {
                    continue;
                };
                if !reopened.contains_key(&p) {
                    reopened.insert(p.clone(), Instant::now());
                    log(&format!("opening {p} again after its update"));
                    std::thread::spawn(move || launch_product(&p));
                }
            }
        }
        // The apps open in this session, for the pages, while one of them is showing.
        if on_page {
            tell_open_apps(&app, false);
        }
        std::thread::sleep(Duration::from_secs(2));
    }
}

fn main() {
    std::panic::set_hook(Box::new(|info| log(&format!("crashed: {info}"))));
    // Started at sign-in (the Run entry / XDG autostart pass it): an icon only.
    let autostart = std::env::args().any(|a| a == "--autostart");
    log(&format!(
        "starting {} ({})",
        env!("CARGO_PKG_VERSION"),
        if autostart { "at sign-in" } else { "by hand" }
    ));
    if autostart && !wanted_now(api_addr()) {
        log("not shown at sign-in: the Launcher's setting is off");
        return;
    }
    let result = tauri::Builder::default()
        // A second start (the Start Menu entry while it already runs): the running one's window.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            show(app)
        }))
        .setup(move |app| {
            app.manage(Mutex::new(Fly {
                anchor: None,
                height: 300.0,
                hidden_at: None,
            }));
            // The window: the service's page (its own fallback page until the service answers).
            // Site settings there navigates to `/tray/do/open-url`: opened here, not loaded.
            let main_handle = app.handle().clone();
            WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
                .title("Vesper Launcher")
                .inner_size(440.0, 640.0)
                .min_inner_size(380.0, 480.0)
                .center()
                .visible(false)
                .on_navigation(move |url| {
                    if url.path() == "/tray/do/open-url" {
                        if from_service(url) {
                            let url = url.clone();
                            std::thread::spawn(move || open_url(&url));
                        }
                        return false;
                    }
                    // Launch or Open an app (its card's button): started here, in the person's
                    // session (one already open comes to the front).
                    if url.path() == "/tray/do/launch" {
                        if from_service(url) {
                            let_apps_come_forward();
                            let (h, url) = (main_handle.clone(), url.clone());
                            std::thread::spawn(move || {
                                launch(&url);
                                tell_open_apps(&h, false);
                            });
                        }
                        return false;
                    }
                    // "Close and update": the app asked to close, in the person's session.
                    if url.path() == "/tray/do/close-app" {
                        if from_service(url) {
                            let url = url.clone();
                            std::thread::spawn(move || close_app(&url));
                        }
                        return false;
                    }
                    true
                })
                .build()?;
            // The flyout: borderless, on top, not in the taskbar, hidden until the icon is
            // clicked. Its page's buttons navigate to `/tray/do/…`: acted on here, not loaded.
            let handle = app.handle().clone();
            WebviewWindowBuilder::new(app, "flyout", WebviewUrl::App("flyout.html".into()))
                .title("Vesper Launcher")
                .inner_size(FLY_W, 300.0)
                .decorations(false)
                // No window shadow: on Windows it puts a white border (and Windows 11's
                // rounded frame) around a borderless window. The page draws its own border;
                // the window behind it is the page's colour, not white, while it loads.
                .shadow(false)
                .background_color(tauri::window::Color(0x1a, 0x1c, 0x21, 0xff))
                .always_on_top(true)
                .skip_taskbar(true)
                .resizable(false)
                .visible(false)
                .on_navigation(move |url| {
                    if url.path().starts_with("/tray/do/") {
                        let (h, url) = (handle.clone(), url.clone());
                        // (Not from inside the webview's callback: the window calls go to the
                        // main thread.)
                        std::thread::spawn(move || flyout_action(&h, &url));
                        return false;
                    }
                    true
                })
                .build()?;
            let tray = TrayIconBuilder::with_id("main")
                .icon(dot("off"))
                .tooltip(tooltip("off"))
                .show_menu_on_left_click(false)
                .on_tray_icon_event(|tray, e| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left | MouseButton::Right,
                        button_state: MouseButtonState::Up,
                        rect,
                        ..
                    } = e
                    {
                        toggle_flyout(tray.app_handle(), Some(rect));
                    }
                });
            // Linux tray icons report no clicks: a menu opens the flyout there.
            #[cfg(not(windows))]
            let tray = {
                use tauri::menu::{Menu, MenuItem};
                let fly = MenuItem::with_id(app, "flyout", "Vesper Launcher…", true, None::<&str>)?;
                let open =
                    MenuItem::with_id(app, "open", "Open Vesper Launcher", true, None::<&str>)?;
                let quit =
                    MenuItem::with_id(app, "quit", "Quit the tray icon", true, None::<&str>)?;
                tray.menu(&Menu::with_items(app, &[&fly, &open, &quit])?)
                    .on_menu_event(|app, e| match e.id.as_ref() {
                        "flyout" => toggle_flyout(app, None),
                        "open" => show(app),
                        "quit" => app.exit(0),
                        _ => {}
                    })
            };
            tray.build(app)?;
            let handle = app.handle().clone();
            std::thread::spawn(move || watch(handle));
            std::thread::spawn(camera::watch);
            if !autostart {
                show(app.handle());
            }
            Ok(())
        })
        // Closing the window hides it: the tray icon stays (Quit is in its flyout). The flyout
        // hides when it loses the focus.
        .on_window_event(|w, e| match e {
            WindowEvent::CloseRequested { api, .. } => {
                let _ = w.hide();
                api.prevent_close();
            }
            WindowEvent::Focused(false) if w.label() == "flyout" => {
                let _ = w.hide();
                if let Some(f) = w.app_handle().try_state::<Mutex<Fly>>() {
                    f.lock().expect("the flyout's state").hidden_at = Some(Instant::now());
                }
            }
            _ => {}
        })
        .run(tauri::generate_context!());
    if let Err(e) = result {
        log(&format!("couldn't run: {e}"));
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tray_icon_has_the_status_in_its_corner() {
        let at = |light: &str, x: usize, y: usize| {
            let i = dot(light);
            i.rgba()[(y * i.width() as usize + x) * 4..][..4].to_vec()
        };
        assert_eq!(at("ok", 23, 23), [0x5f, 0xcb, 0x82, 0xff]);
        assert_eq!(at("attention", 23, 23), [0xf0, 0x6b, 0x6b, 0xff]);
        // The rest is the icon, whatever the status.
        assert_eq!(at("ok", 9, 9), at("off", 9, 9));
        assert_eq!(at("ok", 0, 0)[3], 0);
    }

    #[test]
    fn the_tray_stays_at_sign_in_unless_the_setting_is_off() {
        assert!(wanted_at_sign_in(None, None));
        let on = serde_json::json!({"settings": {"trayAtLogin": true}});
        let off = serde_json::json!({"settings": {"trayAtLogin": false}});
        let older = serde_json::json!({"light": "ok"});
        assert!(wanted_at_sign_in(Some(&on), None));
        assert!(!wanted_at_sign_in(Some(&off), None));
        assert!(wanted_at_sign_in(Some(&older), None));
        // Vesper Camera needs it.
        let camera = |on: bool| serde_json::json!({ "on": on });
        assert!(wanted_at_sign_in(Some(&off), Some(&camera(true))));
        assert!(!wanted_at_sign_in(Some(&off), Some(&camera(false))));
    }

    #[test]
    fn the_site_server_comes_from_the_channel_or_the_join() {
        let o = serde_json::json!({"channel": {"server": "http://192.0.2.10:5555"}, "setup": {"join": {"state": "joined", "server": "http://192.0.2.99:5555"}}});
        assert_eq!(site_server(&o), Some(("192.0.2.10".into(), 5555)));
        let o = serde_json::json!({"channel": {"server": null}, "setup": {"join": {"state": "joined", "server": "booth-server.local:6000"}}});
        assert_eq!(site_server(&o), Some(("booth-server.local".into(), 6000)));
        let o = serde_json::json!({"channel": {"server": null}, "setup": {"join": {"state": "joined", "server": "http://192.0.2.10"}}});
        assert_eq!(site_server(&o), Some(("192.0.2.10".into(), 5555)));
        // Waiting for approval, or not joined: no site.
        let o = serde_json::json!({"channel": {"server": null}, "setup": {"join": {"state": "waiting", "server": "http://192.0.2.10:5555"}}});
        assert_eq!(site_server(&o), None);
        // Left the site, the channel not forgotten yet: no site either.
        let o = serde_json::json!({"channel": {"server": "http://192.0.2.10:5555"}, "setup": {"join": {"state": "notJoined"}}});
        assert_eq!(site_server(&o), None);
        assert_eq!(site_server(&serde_json::json!({})), None);
    }

    #[test]
    fn open_url_opens_only_vesper_site_manager() {
        let site = ("192.0.2.10".to_string(), 5555);
        let ok = |l: &str| open_target(l, Some(&site)).is_some();
        let alone = |l: &str| open_target(l, None).is_some();
        // Site Manager's links (the page's, with `?server=` encoded or not).
        assert!(ok("vesper-site-manager://open?server=192.0.2.10%3A5555"));
        assert!(ok("vesper-site-manager://open?server=127.0.0.1%3A5555"));
        assert!(ok("vesper-site-manager://open?server=192.0.2.10"));
        assert!(ok("vesper-site-manager://open"));
        assert!(alone("vesper-site-manager://open?server=127.0.0.1:5555"));
        // In the browser, from this PC's server or the site's.
        assert!(ok("http://127.0.0.1:5555/admin/"));
        assert!(ok("http://192.0.2.10:5555/admin/"));
        assert!(ok("https://192.0.2.10:5555/admin/"));
        assert!(alone("http://127.0.0.1:5555/admin/"));
        // Google's sign-in page.
        assert!(alone(
            "https://accounts.google.com/o/oauth2/auth?client_id=x&scope=drive.file"
        ));
        // Nothing else.
        for bad in [
            "https://accounts.google.com/",
            "http://accounts.google.com/o/oauth2/auth",
            "https://accounts.google.com:8443/o/oauth2/auth",
            "https://accounts.google.com.example.com/o/oauth2/auth",
            "https://example.com/",
            "http://192.0.2.10:5555/api/v1/site",
            "http://192.0.2.10:5555/admin/?x=1",
            "http://192.0.2.10:8080/admin/",
            "http://192.0.2.10/admin/",
            "http://192.0.2.11:5555/admin/",
            "http://user@192.0.2.10:5555/admin/",
            "http://127.0.0.1:5556/admin/",
            "file:///etc/passwd",
            "javascript:alert(1)",
            "vesper-site-manager://open?server=203.0.113.5%3A5555",
            "vesper-site-manager://open?server=192.0.2.10%3A9999",
            "vesper-site-manager://open?other=1",
            "vesper-site-manager://pcs",
            "vesper-oriel://open",
            "http://192.0.2.10:5555/",
            "http://192.0.2.10:5555/admin",
            "vesper-site-manager://open/x",
            "ms-settings:network",
            "not a url",
        ] {
            assert!(!ok(bad), "{bad} was allowed");
        }
        // Without a site, only this PC's server.
        assert!(!alone("http://192.0.2.10:5555/admin/"));
        assert!(!alone(
            "vesper-site-manager://open?server=192.0.2.10%3A5555"
        ));
    }

    #[test]
    fn a_waiting_update_is_asked_about_unless_put_off_closing_or_asked_by_the_app() {
        let o = serde_json::json!({"status": {"products": [
            {"product": "vesper-oriel", "waiting": {"to": "0.5.8", "since": "2026-12-18T10:00:00Z"}},
            {"product": "vesper-transept", "waiting": {"to": "0.1.4", "since": "x", "later": true}},
            {"product": "vesper-cantor", "waiting": {"to": "0.1.4", "since": "x", "closing": true}},
            {"product": "vesper-x", "waiting": {"to": "1.0.0", "since": "x", "asking": true}},
            {"product": "vesper"}
        ]}});
        assert_eq!(
            to_ask(&o),
            [("vesper-oriel".to_string(), "0.5.8".to_string())]
        );
        assert!(to_ask(&serde_json::json!({})).is_empty());
        let exe = known_program("vesper-oriel").unwrap();
        let o = serde_json::json!({"programs": {"vesper-oriel": exe}});
        assert_eq!(
            program_name(&o, "vesper-oriel"),
            Some(exe.file_name().unwrap().to_string_lossy().into_owned())
        );
        assert_eq!(program_name(&o, "vesper-cantor"), None);
    }

    #[test]
    fn open_starts_only_the_program_the_service_names() {
        let exe = known_program("vesper-oriel").unwrap();
        let o = serde_json::json!({"programs": {"vesper-oriel": exe, "odd": "vesper"}});
        assert_eq!(launch_target(Some(&o), "vesper-oriel").unwrap(), exe);
        assert!(launch_target(Some(&o), "vesper-transept")
            .unwrap_err()
            .contains("isn't installed"));
        assert!(launch_target(Some(&o), "../etc").is_err());
        assert!(launch_target(Some(&o), "odd").is_err(), "not a full path");
        assert!(launch_target(None, "vesper-oriel")
            .unwrap_err()
            .contains("isn't answering"));
    }

    /// Bug run 8 L5: Open and the reopening after an update start only the program the app's
    /// installer puts in place, whatever path an answer on the service's port names.
    #[test]
    fn only_the_apps_own_programs_are_started() {
        let pf = std::path::Path::new(r"C:\Program Files");
        assert_eq!(
            known_program_in("vesper-cantor", true, pf).unwrap(),
            pf.join("Vesper Cantor").join("vesper-cantor.exe")
        );
        assert_eq!(
            known_program_in("vesper-transept", false, pf).unwrap(),
            std::path::PathBuf::from("/usr/bin/vesper-transept")
        );
        assert_eq!(
            known_program_in("vesper-site-manager", true, pf).unwrap(),
            pf.join("Vesper Site Manager")
                .join("vesper-site-manager.exe")
        );
        assert_eq!(known_program_in("vesper", true, pf), None);
        let w = |s: &str| std::path::PathBuf::from(s);
        assert!(same_program(
            &w(r"c:\program files\VESPER ORIEL\vesper-oriel.exe"),
            &w(r"C:\Program Files\Vesper Oriel\vesper-oriel.exe"),
            true
        ));
        assert!(same_program(
            &w("C:/Program Files/Vesper Oriel/vesper-oriel.exe"),
            &w(r"C:\Program Files\Vesper Oriel\vesper-oriel.exe"),
            true
        ));
        assert!(!same_program(
            &w(r"C:\Users\x\AppData\vesper-oriel.exe"),
            &w(r"C:\Program Files\Vesper Oriel\vesper-oriel.exe"),
            true
        ));
        // Anything else the overview names is refused, with why.
        let own = known_program("vesper-oriel").unwrap();
        let evil = if cfg!(windows) {
            r"C:\Users\Public\evil.exe"
        } else {
            "/tmp/evil"
        };
        let o = serde_json::json!({"programs": {"vesper-oriel": evil, "vesper-x": evil}, "reopen": ["vesper-oriel"]});
        let e = launch_target(Some(&o), "vesper-oriel").unwrap_err();
        assert!(e.starts_with(&format!("refused to start {evil}")), "{e}");
        assert!(launch_target(Some(&o), "vesper-x")
            .unwrap_err()
            .contains("isn't an app the tray opens"));
        let o = serde_json::json!({"programs": {"vesper-oriel": own}});
        assert_eq!(launch_target(Some(&o), "vesper-oriel").unwrap(), own);
    }

    #[test]
    fn an_app_is_open_only_when_its_own_program_runs() {
        let w = |s: &str| std::path::PathBuf::from(s);
        let pf = std::path::Path::new(r"C:\Program Files");
        // Windows: the installer's program, case and `/` or `\` aside.
        let running = [
            w(r"C:\Windows\explorer.exe"),
            w(r"c:\PROGRAM FILES\vesper oriel\VESPER-ORIEL.EXE"),
            w("C:/Program Files/Vesper Cantor/vesper-cantor.exe"),
        ];
        assert_eq!(
            open_apps_in(&running, true, pf),
            ["vesper-oriel", "vesper-cantor"]
        );
        // Another copy of an app's program, a look-alike name or another folder: not the app.
        let others = [
            w(r"C:\Users\Ann\Downloads\vesper-oriel.exe"),
            w(r"C:\Program Files\Vesper Oriel\vesper-oriel.exe.old"),
            w(r"C:\Program Files\Vesper Transept\vesper-oriel.exe"),
            w(r"D:\Program Files\Vesper Transept\vesper-transept.exe"),
        ];
        assert!(open_apps_in(&others, true, pf).is_empty());
        assert!(open_apps_in(&[], true, pf).is_empty());
        // Linux: exactly /usr/bin/<app>, case and all.
        let running = [w("/usr/bin/vesper-transept"), w("/usr/bin/bash")];
        assert_eq!(open_apps_in(&running, false, pf), ["vesper-transept"]);
        let others = [
            w("/USR/BIN/vesper-transept"),
            w("/usr/bin/Vesper-Oriel"),
            w("/home/ann/vesper-oriel"),
            w("/usr/local/bin/vesper-cantor"),
            w("/usr/bin/vesper-oriel-old"),
        ];
        assert!(open_apps_in(&others, false, pf).is_empty());
        // A program replaced by an update while it runs is still that app.
        assert_eq!(
            live_path(w("/usr/bin/vesper-oriel (deleted)")),
            w("/usr/bin/vesper-oriel")
        );
        assert_eq!(
            live_path(w("/usr/bin/vesper-oriel")),
            w("/usr/bin/vesper-oriel")
        );
    }
}
