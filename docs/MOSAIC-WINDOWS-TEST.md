# Vesper Mosaic Display on Windows: the owner's test

Lane D11 (`docs/MOSAIC-DISPLAY-PLAN.md` §2, §10, owner decisions 4 and 6) made Vesper Mosaic
Display run on Windows: its installer, its logon task, its screens as borderless windows, the
Launcher's display box role on Windows. It is cross-built and its installer compiles, but no one
has run it on Windows yet. Plan about 45 minutes. Note what fails, with the box's log
(`%ProgramData%\Vesper Mosaic Display\logs\vesper-mosaic-display.log`) and the Launcher's
(`%ProgramData%\Vesper Launcher\logs\`).

## How it works on Windows

- **Session.** Windows shows no picture from a service or a startup task (session 0), so the box
  runs in a signed-in session: the scheduled task **"Vesper Mosaic Display"** starts it at the
  logon of the **display account**, and the PC must sign in to that account automatically after
  every restart (Windows' own setting, `netplwiz`, or Sysinternals Autologon; Vesper never asks
  for or keeps a password). The task is started again every minute while it isn't running (a
  crash is back within about a minute). The box warns (in Oriel's box panel, `GET state`) when
  Windows doesn't sign in automatically, signs in to another account, or the box runs in
  session 0.
- **Screens.** Each monitor is a borderless full-screen window on the desktop, at the desktop's
  mode (no mode switch: change a monitor's resolution in Windows' display settings), shown
  without taking the focus, above other windows, out of the taskbar, the pointer hidden while
  it is over them. Monitors are listed again
  every 2 s (hot-plug): a screen whose monitor goes is reported disconnected and comes back
  with its feed when plugged in again. Windows' monitor names (`\\.\DISPLAY2`) are the screens'
  connector names.
- **Walls.** Each window presents its own picture at its monitor's next refresh through the
  desktop compositor (no flip pair, which is KMS only): the tiles of one box show the same
  picture number, each at its own refresh, so two monitors of one box can differ by up to one
  refresh. Linked boxes use the same `sync/1` path as on Linux.
- **Awake and display power.** While the box runs, Windows doesn't sleep; while a screen is
  meant to be on, it doesn't turn the displays off or start the screen saver
  (`SetThreadExecutionState`; the screen saver is switched off for the session only). The
  window backend can't switch one monitor off: Oriel's power "off" for a screen reports "this
  box can't switch its displays off (window)" (CEC is Linux only). With **every** screen of the
  box switched off, the box lets go of the displays and Windows' own "turn off my screen after"
  time (Settings ▸ System ▸ Power) blanks them; switching one on wakes them again.
- **Program.** A Windows program without a console window. Its log is
  `%ProgramData%\Vesper Mosaic Display\logs\vesper-mosaic-display.log` (the last run's is kept as
  `.old`); a start-up failure and a panic are written there.
- **Firewall.** One program rule "Vesper Mosaic Display" (the box API on HTTPS 5557, IDN
  receiving, discovery and site time). The loopback port 5558 is 127.0.0.1 only.
- **State.** `%ProgramData%\Vesper Mosaic Display`: SYSTEM, Administrators and the display
  account only (the site membership, the loopback join's secret, `screens.json`).
- **FFmpeg.** Only the LGPL DLLs the program decodes with (avcodec and the ones it needs), next
  to `vesper-mosaic-display.exe`; licences in `licenses\`.
- **Start menu** ▸ "Vesper Mosaic Display": "diagnostics" (the box's diagnostics on its loopback
  API, in the browser) and "log" (the log folder).

## What you need

- A Windows 10 or 11 PC (x86-64, a GPU with D3D12 or Vulkan) with one or two monitors.
- A **standard** Windows account for the display, say `display` (not an administrator), and an
  administrator account to install with.
- The site's server running, and a source on the network (a Vesper screen sent over IDN Open
  Protocol, compatible with NDI®). A moving clock or a moving vertical line shows smoothness
  best.
- `vesper-mosaic-display-<version>-setup.exe` (`packaging/windows/build-mosaic-display.sh`) and,
  for part 3, the Vesper Launcher's installer of the same release.

## 1. Installer by hand

1. Sign in as the administrator. Run the installer (SmartScreen: More info → Run anyway; UAC).
   The "Display account" page explains why Windows needs the automatic sign-in. Enter
   `display`, Install.
2. **Look for:** the finish page names `display` and the automatic sign-in; "Open Windows'
   account settings…" ticked opens `netplwiz`. Set the automatic sign-in to `display` there
   (untick "Users must enter a user name and password"; if the box isn't shown, turn off
   "only allow Windows Hello sign-in" in Settings ▸ Accounts ▸ Sign-in options first).
3. Task Scheduler ▸ "Vesper Mosaic Display": trigger "At log on of display", repeating every
   minute; runs as `display`, "Run only when user is logged on"; action
   `vesper-mosaic-display.exe run --displays window --state … --log-file …`.
4. `icacls "%ProgramData%\Vesper Mosaic Display"` lists SYSTEM, Administrators and `display`
   only (no Users), and `icacls "%ProgramData%\Vesper Mosaic Display\logs"` shows them
   inherited. `net localgroup idn` lists `display`. Windows Defender Firewall ▸ Inbound rules:
   "Vesper Mosaic Display" allows the program.
5. `C:\Program Files\Vesper Mosaic Display` holds the program, `avcodec-*.dll` and the other
   FFmpeg DLLs it needs (not `avfilter`/`avdevice`), the task script and `licenses\`.
   `%ProgramData%\Vesper Launcher\launcher.d\vesper-mosaic-display.json` is there, and
   `icacls "%ProgramData%\Vesper Launcher\launcher.d\vesper-mosaic-display.json"` shows SYSTEM
   with full rights.

## 2. The box

1. Restart Windows. **Look for:** Windows signs in to `display` by itself; within a few seconds
   every monitor goes black full screen, no console window, no taskbar button, no pointer.
2. The log shows the box starting: "Vesper Mosaic Display …", "displays: window", the GPU
   adapter, "screen saver off while the box runs", the loopback and HTTPS ports, no errors.
   Start menu ▸ Vesper Mosaic Display ▸ diagnostics opens the box's report in the browser
   (open it from the administrator account, or from `display` with a keyboard).
3. Oriel ▸ Screens ▸ Displays: add the box to the site (or part 3 does it), give a screen a feed.
   **Look for:** the source full screen; Fit / Fill / Stretch, rotation and overscan as on
   Linux; the box panel shows no warning (`http://127.0.0.1:5558/api/v1/state` on the box says
   `"displays": "window"`).
4. Unplug a monitor: Oriel shows that screen disconnected (its feed kept); plug it back: it
   shows its feed again within a few seconds.
5. Leave it for longer than the PC's sleep and screen-off times (Settings ▸ System ▸ Power):
   the screens stay on and the screen saver doesn't start.
6. End `vesper-mosaic-display.exe` in Task Manager (Details): it starts again within about a
   minute.
6a. Display power (Oriel, the box's power controls): switch one screen off: its problem says the
   box can't switch its displays off (window), the picture stays. Set Windows' screen-off time
   to 1 minute, switch every screen off and wait: the monitors go dark (the log: "every screen is
   off: Windows may blank the displays"). Switch one on: the monitors wake within a few
   seconds and show their feeds (no sign-in screen).
7. Turn the automatic sign-in off (netplwiz) and restart, then sign in as `display` by hand: the
   box's panel in Oriel warns "Windows doesn't sign in automatically …". Turn it back on.
8. Two monitors in a 1 × 2 wall (`docs/MOSAIC-WALL-TEST.md` part 1): one picture across both;
   tearing between the two tiles of up to one refresh is expected on Windows (no flip pair).
9. Run the installer again (an upgrade, from the administrator account): it ends the box,
   replaces the files and the box runs again in `display`'s session; the page proposes
   `display`.
10. Uninstall (Settings ▸ Apps): the task, the firewall rule, the Start menu folder and the
    program folder are gone; `%ProgramData%\Vesper Mosaic Display` stays.

## 3. The Launcher's display box role

1. Uninstall the box (part 1 step 10 left the state folder: that's fine). With the
   automatic sign-in to `display` set, install the Vesper Launcher as the administrator and
   join the site in its wizard. Upload the box's installer and its `.minisig` to Vesper Site Manager ▸
   Updates (or let the server bring the release from GitHub).
2. Choose the role "Display box". **Look for:** the role's text and its note ask for the
   automatic sign-in; the steps: stop the Vesper server, install Vesper Mosaic Display, start
   it "(at the display account's automatic sign-in)", join the site. All done within about two
   minutes, the box in Oriel's Screens ▸ Displays with the Launcher's machine ID
   (`%ProgramData%\Vesper Mosaic Display\launcher\launcher-machine-id` holds it).
3. The task runs for `display` (the installer, run silently by the Launcher as SYSTEM, took the
   automatic sign-in's account). If `display` isn't signed in at that moment, the start step
   still succeeds and the box starts at its next sign-in.
4. Switch the role off (to none): Task Scheduler shows the task disabled, the box ends; the
   screens show the desktop. Update the box from Oriel while the role is off: the task stays
   disabled. Switch the role back on: the task is enabled and the box runs again.

## What to report

For each step: done as described, or what happened instead (a photo of the screens helps),
with the box's log and, for part 3, the Launcher's step messages (its window ▸ Setup).
