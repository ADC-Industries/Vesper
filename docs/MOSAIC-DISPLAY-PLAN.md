# Vesper Mosaic: Vesper's own display box software (plan)

**Owner's decision (2026-11-28):** Mosaic display boxes run Vesper's own program, **Vesper
Mosaic**, instead of the IDN Node with IDN's display service (`idn-display --service`).
This reverses the 2026-11-25 "option A" (`docs/MOSAIC-PLAN.md`, `docs/PRODUCTS.md` "Vesper
Mosaic"). "Mosaic" stays the name of the displays and signage system in Oriel. Vesper keeps
using IDN's protocol **libraries** (receiving sources, discovery, site trust, frame sync), not
the Node or display service programs, on a display box. IDN Node display boxes are dropped from
Mosaic once migrated (the Launcher moves them, [below](#7-launcher-the-display-box-role-and-migration)).

**Owner's decisions (2026-11-28, later): no separate IDN Node, the Node embedded.** There is
no separate IDN Node installer or package on any machine (the `vesper-idn-node` package and its
`idn-node-v…` releases go). Instead the Node's core runs **inside** Vesper's own programs through
IDN's supported hosting API (`idn_node::host`, since IDN v0.3.8-Beta25; v0.4.40-Beta75 now): the Vesper server and
Vesper Mosaic each host the machine's Node. That keeps what the Node gives (PTP site
time, routers, shared-memory transfer between programs on one machine, one machine identity)
without a second install ([§6a](#6a-vesper-and-the-embedded-idn-node)).

What stays as built: the site's server manages displays (`crates/vesper-server/src/mosaic/`),
`mosaic.json`, the model (boxes, screens, feeds, settings, channels, walls, the logo), the API
(`/api/v1/mosaic/…`) and Oriel's Screens ▸ Displays. What changes is the program on the box and
the small part of the site's server that talks to it (`mosaic/client.rs`) and everything that
used an installed Node (`mosaic/node.rs`: a client of the machine's Node, the logo's `media_send`,
the display service switch).

## Recommendations at a glance

| Question | Recommendation |
|---|---|
| Program | Its own crate, binary and package: `crates/vesper-mosaic-display`, `vesper-mosaic-display` |
| Linux output | KMS/DRM without a desktop, the server's existing `Kms` display source, moved into a shared crate |
| Windows output | The server's borderless full-screen windows (auto sign-in still needed) |
| Receiving | IDN's `input` API through `output::idn_live`; SpeedHQ decoded by the library, H.264/HEVC through `idn-ffmpeg` (VA-API) |
| Walls | `sync/1` (`InputConfig::sync`) per tile, group `wall:<name>`, on the site's PTP clock from the embedded Node; frames handed over early (`with_lead`) and flipped at the vblank nearest their `present_at`; one box's tiles flip together |
| Signage | Boxes keep receiving rendered channels; add a **fallback slideshow** of the channel pushed to the box for offline resilience; no full local signage player |
| Management | The box's embedded Node is its site membership; it serves a small HTTPS API with its site LAN certificate; the site's server polls it with tokens of audience `app:vesper-mosaic-display` |
| Channels | IDN routers in the site server's embedded Node (the Node's `routers` setting), so any receiver compatible with NDI® can follow a channel by name |
| The Node | Embedded through `idn_node::host` in the server and the box; one Node per machine (if an installed Node runs, connect to it as a client); `vesper-idn-node`, its releases and the Launcher's Node installing are removed |
| Launcher | The display box role installs Vesper Mosaic; existing IDN Node boxes are migrated (Node package removed) when an admin says so |
| Diagnostics | IDN's doctor library (`idn_doctor`) plus Vesper's own checks |
| ARM | x86-64 first; aarch64 later (also skipped by the IDN library for now), shipped only once it holds 1080p60 |

## 1. What the program is

| | A mode of `vesper` (`vesper --mosaic-display`) | A separate binary (`vesper-mosaic-display`) |
|---|---|---|
| Size and dependencies | The whole server: Codex, Site Manager, whisper.cpp (captions), translation, pptx/pdf, scripture, axum routes, FFmpeg's full `media` player | Render, outputs, displays, the IDN library, a small HTTPS API; FFmpeg's decoders only |
| Attack surface on an unattended box | Every server route compiled in, switched off by flags | Only the box's own API |
| Updates | Every server release updates every box (a captions fix restarts the lobby screens) | Its own release line (`mosaic-display-v…` tags), updated when it changes |
| Shared code | Free | Needs the display code split out of the server (one lane) |
| Packaging | One package | One more `.deb` and Windows installer (the Launcher's machinery already handles products) |

**Recommended: a separate crate and binary**, `crates/vesper-mosaic-display` (package and binary
`vesper-mosaic-display`, product name "Vesper Mosaic"). A display box is the machine
we most want small, boring and rarely restarted, and the Launcher plan already keeps its own
binary for the same reason. It reuses, rather than copies:

- **`render`**: the renderer and its one wgpu device per process (the Vulkan loader rule). A
  screen of the box is a render screen whose video-input layer shows the live source
  (`render::live`, NV12 upload and YUV → RGB on the GPU), with fit / fill / stretch, rotation
  and overscan as the layer's geometry (`geom.rs`), and the wall tile as a crop of the
  canvas. Identify and test patterns are `render::patterns` (`TestPattern`, the identify
  label), as on the server.
- **`output`**: `idn_live` (`SourceWatcher`, `LiveInput`, NV12 packing, field weaving, HX
  decode through `idn-ffmpeg`), `FrameSink`, `convert`.
- **A new `crates/displays` crate** split out of `crates/vesper-server/src/displays.rs` and
  `displays/window.rs`: `DisplaySource`, `Kms` (sysfs listing, DRM modes, dumb buffers, page
  flips, `FlipPair`), `WindowDisplays`, `FakeDisplays`, `NoDisplays`, `watch`. The server
  depends on it unchanged in behaviour; the `--displays` choice stays in the server.
- **From the server's output worker** (`crates/vesper-server/src/outputs.rs`): the crop / scale
  of a tile and `apply_blend` move into `output` (or the new crate) so both programs use the
  same tile maths. The box does the crop on the GPU (one render per screen); the CPU version
  stays for the server.
- **`protocol`**: a `mosaic_box` module with the box API's types (shared by the box and the
  site's server, so `mosaic/client.rs` and the box can't drift); TypeScript bindings only where
  Oriel shows them.
- **The embedded Node** (`idn_node::host`, `Config::hosted`) for the box's site membership,
  site clock and address, through the same small shared module the server uses to host its
  Node (written once, in a crate both depend on, not copied); `TokenCheck::builder(..).membership(..)`
  against the hosted Node's enrollment for tokens.

Not on the box: `vesper-codex`, `idn-site-manager`, `idn-captions`/whisper, `vesper-translate`,
`pptx-import`, `pdf-writer`, `vesper-scripture`, the `media` file player (until the fallback
slideshow needs video loops, [§5](#5-signage)).

**One process per box**, one wgpu device, one renderer; a thread per screen output (as the
server's output workers); **one receiver per distinct source**, shared by every screen showing
it (the server's `live_sources::LiveReceiver` model), so a one-box wall decodes its source once.

## 2. Output

- **Linux: KMS/DRM, no desktop.** The `Kms` display source as the server uses it today
  (`docs/DISPLAY-OUTPUTS-PLAN.md`): connectors and EDID from sysfs, exact modes from the DRM
  ioctls, three dumb buffers per screen, a page flip per frame at vertical blank. The box runs
  as a system service `vesper-mosaic-display.service` (its own user in the `video` and `render`
  groups, `After=plymouth-quit-wait.service`), the first opener of the card and so its DRM
  master. **This removes today's desktop requirement** (the old PRODUCTS text) and the
  dependency on IDN's headless display mode. A box that does have a desktop on the card falls
  back to windows (`platform_source` already chooses), with a health warning.
- **Windows: borderless full-screen windows** (`WindowDisplays`, presented from the shared
  device). Windows shows nothing from session 0, so a Windows box still signs in
  automatically and the program starts in that session (a logon task the Launcher installs),
  as the IDN display service needed. As built (D11): the scheduled task "Vesper Mosaic
  Display" at the display account's logon (its installer, `vesper-mosaic-display-task.ps1`),
  restarted every minute; a Windows program without a console, its log in the state folder;
  the PC kept awake while it runs (`SetThreadExecutionState`, the screen saver off for the
  session), the displays let go while every screen is switched off (D10's `DisplayHold`; the
  window backend can't switch one monitor off, so `set_power` says so); warnings in `GET state` for no automatic sign-in, another account's, or session 0
  (`crates/vesper-mosaic-display/src/win.rs`). Windows are shown at the desktop's mode (no mode
  switch). Walls: each window presents at its own monitor's next refresh through the desktop
  compositor (no `FlipPair`, which is KMS only), so one box's tiles can differ by up to one
  refresh; linked boxes use `sync/1` as on Linux. Owner's test: `docs/MOSAIC-WINDOWS-TEST.md`.
- **Multiple outputs per box**: every connected connector is a screen, numbered and named
  (`HDMI-A-1`), its feed and settings kept by connector name (like the display service's
  `screens.json` by screen name), so a box keeps its screens when another is unplugged.
- **Hot-plug**: `displays::watch` (2 s re-list). A screen whose connector goes is reported
  `disconnected` (kept, its settings too); plugging it back restarts it with its feed.
- **Resolution and refresh**: the display's preferred mode by default; an admin picks another
  from the screen's `modes` (`Display::resolve_mode`). New per-screen setting `mode`.
  Frames are presented at the next vblank: a 59.94 source on a 60 Hz mode repeats a frame now
  and then (as on the server). Locking to the source rate (choosing a matching mode
  automatically) is later work.
- **Pixel path (MVP)**: picture → GPU (render) → read back → XRGB8888 dumb buffer. The
  renderer already reads every frame back, and the KMS sink is proven. Cost at 1080p60 is one
  8 MB copy per frame and screen; at 2160p60 about 2 GB/s per screen, which a small x86 box may
  not sustain. A GPU-direct present (GBM / dma-buf scan-out, or a public `VK_KHR_display`
  surface in a later wgpu) is the planned improvement, already listed in the display outputs
  plan; it is a stage of its own, measured first.
- **HDR, 10-bit out, adaptive sync**: out of scope.
- **Power**: DPMS off/on through KMS (connector property) on every Linux box; HDMI-CEC where
  the hardware has it ([§4](#4-features-kept-from-todays-mosaic)).

### Display power, as built (D10)

- **The box** (`POST power {screen?, on, cec?}`, capability `power`; `cec` too while it has a CEC
  device): **DPMS** through the display source: on KMS the connector's `DPMS` property, set as
  the card's DRM master (off disables the CRTC; the screen's render thread keeps running but
  nothing is flipped while it is off, and a screen that starts while off is switched off again
  after its mode set). Windows boxes (windows) can't yet: the box says so in the screen's power
  `problem` (lane D11). Every switch goes through one seam, `power::DisplayHold` (`take` while
  any screen is meant to be on, `release` when all are off; nothing on Linux), where the Windows
  box's keep-awake (`SetThreadExecutionState`, the screen saver) plugs in. **HDMI-CEC** (Linux only, owner decision 7), off by default per screen:
  IDN's `idn-cec` library on the kernel's `/dev/cecN` (*Image View On* / *Standby* to the TV, *Give Device Power Status* to
  read it, asked again every minute while CEC is used). The box takes a Playback logical address
  on an adapter that has none, else uses the one it has; it needs read-write access to
  `/dev/cec*` (group `video`, which the service's user is in, and `DeviceAllow=char-cec` in the
  unit, whose `DevicePolicy=closed` refuses other devices). An adapter that names its DRM
  connector goes with that screen; adapters that don't (USB) go to the connected screens left,
  one each, by number. `GET state` gives each screen's `power`: `on` (what it was told; every
  screen is on when the box starts), `state` (`on` / `standby` as switched, the TV's own answer
  where CEC is used and it answers, else `unknown`), `cecDevice`, `cec`, `problem`. The box's
  diagnostics have a "CEC present" line (`box.cec`). **TV volume** (as IDN Beta69's display
  service `tv` has it): `POST tv` takes `volume: up|down` with `steps` (1–20) and `mute:
  true|false|"toggle"`: the remote's keys (*User Control Pressed* Volume Up / Volume Down /
  Mute, then *User Control Released*) to the TV, after a power or input ask and in that order;
  `mute` true or false asks *Give Audio Status* first and presses the key only when it differs
  (where the sound isn't said: *Mute Function* or *Restore Volume Function*, which set it
  either way). Keys after a power or input ask wait (up to 4 s) for the TV to say it is on, and
  are not sent when it doesn't; keys alone while it says standby are refused (it is asked again
  first). *Give Audio Status* goes to the Audio System (a sound bar or receiver, address 5)
  first, else to the TV, and whoever answered is asked first next time. Where it is said, the
  screen's `tv` has `volume` (0–100) and `muted`, asked with its power while the TV is on; a
  TV whose sound isn't said is asked again only every 10 minutes and once after a key press.
  No volume set to a number (HDMI-CEC has none). Capability `tvVolume`; Oriel's TV row has
  Vol −, Vol +, Mute (disabled while the TV says standby; presses made while one is on its way
  go in one next ask with `steps`).
- **The site's server** keeps each box's power in `mosaic.json` (`power`: the weekly
  `schedule` in the server's time zone, manual commands, the screens that use CEC). A manual
  Off / On for a box or a screen holds until the box's next scheduled change (without a
  schedule: until changed); a new schedule ends them. The 5 s poll sends a box what it should
  be wherever it differs, so a scheduled change lands within a poll, and a box that restarted
  (on) is switched off again. Routes: `POST /mosaic/boxes/{machine}/power`,
  `…/screens/{n}/power` (`cec`: admins), `PUT /mosaic/power-schedule {machines, events}` (one
  schedule for a group of boxes). A change at a time the clocks skip happens just after the gap;
  one at a time that happens twice, the first time.
- **Oriel** (Screens ▸ Displays): Power in a Vesper box's screen panel (the display's state, Screen
  off / on, HDMI-CEC for the screen, All screens off / on, what holds the power now), "Display
  off" on the screen's tile, and the Display power section (each box's schedule and state, the
  schedule editor for one box or several).

**HDMI-CEC on a PC without it.** Most PC graphics (Intel, AMD and NVIDIA desktop GPUs, most mini
PCs) don't wire CEC to their HDMI port, so the box finds no `/dev/cec*` and switches displays
with DPMS alone. Many TVs don't go to standby on DPMS (they show "no signal" and stay on). A
**USB-CEC adapter** between the box's HDMI output and the TV adds CEC: the Pulse-Eight USB-CEC
adapter, supported by the kernel's `pulse8-cec` driver (on Ubuntu: `linux-modules-extra` and
`inputattach --pulse8-cec /dev/ttyACM0`, as a systemd unit, so `/dev/cec0` appears at boot), or a
DisplayPort-to-HDMI adapter whose chip passes CEC (the kernel's DP CEC tunnelling, `/dev/cecN`
named after its connector). Then tick HDMI-CEC for that screen in Oriel. Some TVs need CEC
switched on in their own menu (Anynet+, Bravia Sync, SimpLink, …).

**Owner test procedure (needs real hardware; not run in CI).**
1. A Linux box running Vesper Mosaic under KMS, a monitor on HDMI-A-1: Vesper Site Manager ▸
   Displays ▸ its screen ▸ **Screen off**. The monitor goes to standby (its power light) within a
   second; the screen's power says Standby. **Screen on**: the picture is back within a couple of
   seconds, at its mode. Restart the box's service while off: within 5 s of it starting the
   monitor goes off again.
2. A TV with CEC switched on in its menu, through a GPU with CEC or a USB-CEC adapter: the
   box's diagnostics say "HDMI-CEC present: screen 1 on /dev/cec0". Tick **HDMI-CEC**, then
   **Screen off**: the TV goes to standby (not just "no signal"); **Screen on** wakes it on the
   box's input. Switch the TV on with its remote: within a minute the state reads On (wanted
   off), and the next poll switches it off again only after a change (it is not fought: the
   box was already told off).
3. Schedule: in Display power, set "every day, now + 2 min, off" and "now + 4 min, on" for the
   box; watch the screens go off and on within 5 s of those times. Press **On** while it is off:
   it stays on until the next change. Optional: a box whose clock crosses a daylight saving
   change overnight keeps the wall-clock times.
4. Report the TV's make and model, the CEC device (GPU or adapter) and anything that didn't
   follow.

## 3. Receiving

- **IDN sources (compatible with NDI®)** through the public `input` API, via `output::idn_live`.
  Discovery through the site's discovery server once the box is enrolled (as
  `live_sources::discovery_server` does), mDNS before. Encryption with the box's site membership
  (the embedded Node's enrollment; `SecureConfig::with_site`, the IDN link's `LinkConfig`), so
  sources of the site are received as from an enrolled device.
- **Channels** are IDN routers in the site server's embedded Node
  ([§6a](#6a-vesper-and-the-embedded-idn-node)): a screen following a channel receives the
  router's name like any source, and a channel change is one router switch.
- **Decode**: SpeedHQ (Vesper's own outputs and most senders) is decoded by the library on the
  CPU, late pictures skipped (`skip_late`). H.264 / HEVC (NDI|HX cameras) through `idn-ffmpeg`
  with `default-features = false`, software first and VA-API (Linux) / D3D11VA (Windows) as
  the library chooses; its `gpu` feature (pictures kept on our device) is a later optimisation.
  Linux: the system FFmpeg libraries from apt (a `Depends`, as the server's); Windows: the same
  LGPL shared FFmpeg the server bundles.
- **Latency targets** (added by the box, source frame received → light): unsynced, at most one
  frame of decode + render/readback plus the wait for the next vblank: **≤ 2 frames** (33 ms at
  60 Hz). A synced wall adds the group's delay (`SyncDelay::Auto`, typically 2–3 frames); frames come
  early by the lead (`SyncConfig::with_lead`) and are queued for the vblank nearest `present_at`. Measured
  with a test source carrying a timecode, on the reference x86 box, as a lane gate.
- **Audio out (optional, per screen)**: the source's sound on a sound card (an HDMI output) through
  the `audio` crate (`idn-audio`: ALSA, WASAPI), with the existing `MosaicSound` settings (card,
  level). Played as it arrives, delayed by the screen's group delay on a wall; off by default.

## 4. Features kept from today's Mosaic

| Feature | How Vesper Mosaic does it | Reused |
|---|---|---|
| Single display | One screen, one feed full screen | `render`, `idn_live`, `displays::Kms` |
| Wall, one box | Each screen a tile (`MosaicTile`: rows, cols, row, col, bezel and screen mm) cropped from one received picture; on one card the tiles flip together | `FlipPair` (Fill/Key), tile maths from `outputs.rs` |
| Wall, linked boxes | Each tile's input with `sync: SyncConfig::new("wall:<name>", SyncDelay::Auto)`; health from `InputStats::sync` into the existing `MosaicSync` (group, mode, delay, late) | `sync/1` in the IDN library; `mosaic/mod.rs` wall code unchanged |
| Bezel compensation | Tile crop leaves out the bezel width in the canvas, as today's tile settings | `MosaicTile` |
| Channels | Screens receive the channel's router; the site's server switches the router ([§6a](#6a-vesper-and-the-embedded-idn-node)) | `mosaic/mod.rs`'s existing router code (`sync_routers`), on the server's own embedded Node |
| Identify | The identify label (box, screen, and a wall tile's "Wall R1 C2 of 2×3") over the picture for N s | `render::patterns` |
| Test patterns | `TestPattern` per screen or all | `render::patterns` |
| Fallback | Last picture held N s → the site's logo → black, per screen (`MosaicFallback`), drawn locally | `render` (logo as an image layer) |
| Keeps showing while the server is down | Feeds, settings, walls and the logo in the box's state folder (`screens.json`); at boot the box shows its feeds without asking anyone | — |
| Health | Per screen: `idle`, `connecting`, `playing`, `lost`, `fallback`, `disconnected`, with fps, drops, decode errors, sync figures | `MosaicScreenStatus` |
| Thumbnails | A JPEG of what a screen shows, made from the read-back frame on request | `image` |
| Logo and media pushed | `PUT /api/v1/media/{name}` from the site's server (size and hash checked, written atomically). Replaces `media_send` and the `logo-a`/`logo-b` turns: a screen shows the new file as soon as it is whole | — |
| CEC power *(suggested)* | IDN's `idn-cec` library on Linux kernel CEC (`/dev/cecN`, standby / image view on) where the box has CEC on its HDMI (many mini PCs don't: a USB-CEC adapter, documented); DPMS where not. Power by group and on a schedule in Oriel. Windows: DPMS-like monitor off only | new, small |

## 5. Signage

Signage is rendered today by the site's server as channels (`docs/SIGNAGE-PLAN.md`: one screen
and one IDN output per channel, schedules, zones, feeds, weather, overrides through the full
renderer and Codex content).

| | Receive rendered channels (today) | Play signage on the box |
|---|---|---|
| Work | None | The signage player, schedule, feeds, weather, compose and Codex content (presentations need fonts, themes, the slide renderer) on every box: most of a Vesper server |
| One channel on many screens | Rendered once | Rendered per box, may drift |
| Server down | Fallback (last picture, logo) | Keeps playing |
| Overrides (emergency messages) | Instant, one place | Must reach every box |

**Recommended: boxes keep receiving rendered channels, plus a fallback slideshow.** For a box
following a signage channel the site's server pushes, with the logo's mechanism, the channel's
current playlist as rendered stills (one PNG per item, rendered by the server's renderer at the
box's size, with each item's duration; video loops as files in a later step), refreshed when
the playlist or schedule slot changes. When the channel's source is lost beyond the fallback
time the box plays that slideshow instead of the logo, with a small "offline" mark an admin can
turn off. The schedule, feeds and overrides stay on the server. This covers the requirement
"unattended for weeks, with automatic recovery" without a second signage engine. Full local
playback stays possible later (owner decision 3).

**As built (D9).** The site's server renders each playlist item for a whole screen (no zones:
a clock or ticker would be stale) at the box screen's mode, turned with the screen; videos are
left out for now. The box keeps the stills by SHA-256 in its state folder and plays a screen's
set when the feed is lost beyond the hold (a fallback of `last` keeps holding instead). An
admin switches it per screen (Screens ▸ Displays, on by default); a wall's tiles get none.

**As built (O1).** While the stills play, the box draws a small dim pill in the bottom-right
corner of the picture as the audience sees it ("Offline · showing saved slides", an amber dot
before the words; about 3 % of the short side high), turned with the screen and inside its
overscan. An admin switches it off per screen next to the Slideshow switch (on by default); the
site's server sends the switch with the set (`noMark`), and the box keeps it with the set. A box
without fonts draws the pill and dot without the words.

**The site doesn't answer.** After 10 s without its site (over the link and on the network) the
same pill says "No response from <site> - Searching" on every screen that shows no live picture,
whatever its fallback (over the slideshow's stills only where the mark is on; on a wall, in the
corner of the whole picture), until the site answers.

## 6. Management protocol

**Identity and joining.** The box's embedded Node is the machine's IDN site device (hosted with
`Config::hosted` in the program's state folder), joined with a join code the site's server
makes for this machine (`POST /updates/launchers/{machine}/join-code`, which the Launcher asks
for; the old `idn-join` path is gone), handed to the
program locally: `vesper-mosaic-display join CODE [--site HOST]`, which joins the hosted
Node by the API `idn_node::host` documents since Beta26). It then appears in the site's devices (Vesper Site Manager ▸ Devices, its
health and removal as for any device), gets the site's encryption for receiving, and its **site
LAN certificate** (`lan_cert`) for its HTTPS port, as the display service had.

**Remembered sites (Beta27).** The Node keeps its membership of several sites, one active (a
volunteer's box serving two churches): joining another site while in one adds it and keeps the
active one remembered; a site it remembers is switched back to without a code
(`vesper-mosaic-display join CODE --site HOST` with that site's host switches; when that site
refuses the box after the switch, as one that removed it while another site was active does, the
code is sent after all); `leave` leaves the active site only; `vesper-mosaic-display forget
NAME` (the service stopped, as for `leave`) forgets a remembered site that isn't active (its name,
slot or id; IDN's `Handle::forget_site`), on someone's word: IDN's own setup commands may refuse a
Node a program hosts, so the box's diagnostics point to this command. A box's and a Launcher PC's Node may switch by itself to the
one other remembered site it finds when its own is out of reach for 2 minutes (IDN's default);
**a Node a Vesper server hosts never does** (`auto_switch: Some(false)`: its outputs mustn't
move mid-service). A server that is only the client of a Node another program runs (one
installed by hand) holds that Node's auto-switch back while it is connected (Beta28:
`Node::hold_site("presentation server")` right after connecting and again after a reconnect,
`release_site` at a clean stop; since v0.3.9-Beta29 IDN's client also sends the hold again
itself when it reconnects; the Node lets go itself when the connection ends; switching by
hand still works; the Node's panel and `idn-node sites` list the hold). Only a hold the Node
refuses is logged, naming the Node's setting `sites.auto_switch` (its panel). Such a server
reads that Node's remembered sites and notices over its own connection (`Node::sites`,
`Node::notices_since` about every second, the place passed back, the sites read again when some
notices were lost), shown as for a hosted Node. The server's own site: a hosted
Node that is still a device of the server's site but active in another site it remembers is
switched back (as a join would move it); one this site removed is never switched into its
revoked membership: the server forgets that membership on its hosted Node itself (logged; a
refusal is reported with why) and joins it with a code (the Site Manager lets a removed machine
in again only once an admin allows it in Vesper Site Manager ▸ Devices; the server doesn't undo a removal). A
box's `GET state` lists its remembered sites (`sites`) and its Node's latest switch, revocation
or "too many sites" (`siteNotice`); the server carries them to Oriel's box panel ("Switched to
… (auto)"), the box's diagnostics list them (`box.sites`, `box.site-notice`), and the Launcher's
This PC shows them (read-only). The display box role leaves a box in this site as it is; one whose
active site is another joins this one too. Box tokens are kept per site (`site_of`), and
`GET /api/v1/server` says the site's id so Oriel picks the key of the server's site.

**Joining, as built (Beta26).** Only the process hosting the Node can join it
(`join_with_code`), so the running service takes the code itself: `POST join {code, site?}` on
its loopback port (127.0.0.1 only: a request naming another host or carrying a browser's
`Origin` is refused, and so is one without the service's secret, made at each start in
`<state>/loopback-secret` (0600, the service's user: only root and that user can read it, so
other local users can't join the box to a site of theirs; the CLI sends it in
`X-Vesper-Box-Secret`); the code is never logged), and `GET join` there tells the membership
(`state`, `codeLeft`, `server`, `error`). `vesper-mosaic-display join CODE` forwards to it while
the service runs (the Launcher's `mosaicJoin`, after `mosaicOn`), and only joins itself, hosting
the Node with the box's state folder, when no service runs. Run as root, `join` and `leave`
first become the state folder's owner (the service's user, with its groups), so a Node they
host never leaves root's files in the service's state. A service that came up as the client of
a Node `join` hosted for a while looks again every 5 s and hosts the Node itself once that one
stops. The site's address: `--site` (the site server's host name or IP address alone: a site's
discovery server is always on IDN's standard port **5959**, which nothing in Vesper moves, so a
port given is refused with a plain message), else
the one the box has, else the one site that site search finds (several: `--site` required). It
then follows the membership: `code_accepted` (waiting for approval), `enrolled`, `wrong_code`
with the tries left, `code_expired`, `code_needed`. Exit codes: 0 joined, 2 bad input or several
sites, 3 can't from here (another program runs the machine's Node, or the service isn't ready
yet), 4 waiting for approval, 5 refused, 6 no answer in time, 7 the running service is another
IDN Node's client and can't join (its `POST join` answers `409 otherIdnNode`; not worth trying
again). `leave` and `forget NAME` need the service stopped
(they aren't offered on the loopback port: anyone on the box could take it out of its site). The
box's API checks tokens with `token_check(AUDIENCE).pinned()`, which follows the membership, so
a join or leave needs no restart. The site's server names its own hosted Node to its Site
Manager as the machine it runs on (`host::Config::host`) and, after each start of the Site
Manager, tells the Node that this Site Manager is its own (IDN Beta64:
`Handle::set_own_site_manager(Some((dir, "127.0.0.1:<discovery port>")))`; `None` at its stop):
the Node is then in the site with no code or approval, never counts against a site restore, and
is in the restored site after one. Only when it couldn't tell the Node so (no Node hosted here)
does the server let its own Node in by the older steps: while
that Node isn't a member it opens the approval window for about two minutes (again at most every
five, and after three windows without it no more until the Node's status or the join mode
changes, shown as `idnNode.admissionProblem`), approves only that fingerprint, and closes the
window once it is in (audited as the server); anyone else asking meanwhile waits for an admin:
while other requests wait, the window isn't closed (closing cancels them) but runs out, and
the server never closes a window it didn't open. On a site whose join mode needs a code
(`code_and_approval`) it opens no window: it issues a join code (single use, as every code) and
hands it straight to its own hosted Node (`Handle::join_with_code`; the Node's site address set
to this site first when it has none, never moved from another site's), approves the request
the Node then makes (that fingerprint only), and takes the code back if it is still unused after
those two minutes, refused, or left over once the Node is in or the join mode changes. The code
is never shown or kept with the admins' codes, none is issued while the site holds its four
codes already (another would burn an admin's oldest), the join mode is never changed, and the
same pacing and three tries apply (audited as the server: `own_node/join_code`,
`own_node/join_code_cancel`).

**The box's API** (`/api/v1/`, HTTPS on port **5557** on the network with its LAN certificate;
plain HTTP on `127.0.0.1:5558` for the Launcher's health check and diagnostics). The shape follows
the display service's, so `mosaic/client.rs` changes little:

- `GET box` (product, version, API version, capabilities, its fingerprint and machine ID),
  `GET state` (screens: connector, number, name, connected, modes, feed, settings, status,
  stats, sync), `GET thumbnail?screen=N&width=W`;
- `POST feed {screen, source}`, `settings {screen, …}` (fit, rotation, overscan, mode, sound,
  fallback, wall; only fields sent change, as today), `identify`, `test_pattern`, `power`;
- `PUT/DELETE media/{name}` (the logo), `GET media` (what it has, by hash);
- `POST link` `{token}`: the site's server hands the box's IDN Node an enrolment token for
  the site's link (`docs/REMOTE-ACCESS-PLAN.md`, L3b). The box answers at once, `202` with its
  link (`joining`), and joins in the background (a join waits up to 30 s for the site's answer,
  longer than the server's 4 s for this call); one join at a time: a token that comes while one
  runs isn't used. `GET link` gives the link and why the last join failed (`error`). These two
  are the calls that go to the box's address over HTTPS: every other call goes over the site's
  link (the box's link service `vesper.mosaic`, HTTP/1.1 on each stream, the same tokens; L3c),
  and a box not on the link yet reads "the box isn't on the site's link yet" until it is.
- `GET slideshow`, `PUT slideshow/stills/{sha256}`, `POST slideshow` (a screen's fallback
  slideshow: stills by hash, then the set with order, durations and whether the "offline" mark
  is drawn; as built in D9 and O1);
- `GET diagnostics` ([§8](#8-diagnostics)).

**Who may call it.** The site's server issues a token per box through the Site Manager it hosts,
as today (`Handle::issue_token`, user `vesper-mosaic`, scope `control`, one hour, renewed ten
minutes before it ends), but with Vesper's own audience **`app:vesper-mosaic-display`** and
`machine` = the box's fingerprint, instead of IDN's engine `display`. The box checks it locally
with `TokenCheck::from_enrollment("app:vesper-mosaic-display", enrollment).pinned()` (as a Vesper
server checks client keys): site CA signature, site, exact audience, this machine only (`.pinned()`
also refuses a token for any machine, `*`), lifetime. Refusals are IDN `TokenError`s, answered as
401 with their sentence. The enrollment is the hosted Node's (`host::Handle::enrollment()`;
`None`: not enrolled, refuse every token); the program keeps no second enrollment of its own. IDN's own services refuse `app:` tokens and ours refuse theirs. This
replaces the display service's token; nothing else on the box accepts changes from the network.

**Finding a box.** The machine's Launcher already reports to the site's server every 30 s with
its machine key; its report gains `mosaicDisplay {fingerprint, port, version}`. The site's server
matches it to the site device by fingerprint and reaches the box at the address its Node reports to the
site (`host::Handle::site_address()` on the box, reported with its state), else the report's
source address (overridable by an admin as today; `MosaicBox.addressFrom` gains `launcher`). Since
L3c the address is used only for the box's link token (`POST link`); the rest goes over the
site's link to the box's own machine. The address is
untrusted on purpose: HTTPS accepts only that fingerprint's site certificate
(`Authority::lan_client_config(fp)`, unchanged). A box is keyed in `mosaic.json` by its
**Launcher machine ID** as well as its fingerprint, so a re-joined box (new fingerprint) or a
migrated one keeps its screens and walls.

The report's fingerprint is only a **claim** (the Launcher's key proves its machine, not the
box): the box is bound to that machine ID, and what was kept for the machine under another
fingerprint follows it, only once the box itself, read over its own pinned certificate, says
`machine` = that ID in `GET box`. A box that says another machine isn't bound to it but is still
driven by its own fingerprint, as before claims, with a note (restart its service so it takes
its Launcher's machine ID). Until then the claim drives only a device that is nothing else (not
bound to another machine, no Vesper server, no display service on, not added by hand); a box
bound to another machine or added by hand is read through the claim (`GET box` only, every 30 s)
so it can still confirm it. A confirmed claim always wins over another machine's. A kept box is
never dropped by a re-key (the old one stays when the new fingerprint has screens, or while the
old fingerprint is still online; the new one is bound only once the move is done, so it happens
when the old one goes offline). Two boxes reporting one machine ID (a copied system image) both
stay listed while both are online, each with its own screens and a note.

The box's reported site address is taken only as a bare IP address of another machine (never a
URL, loopback or unspecified); the server tries where the box answered last, that address, the
Launcher's latest address and the Site Manager's address for its Node, moving on from one that
fails (a box whose IP changed is found again). A confirmed box stays listed while its IDN Node
is online in the site, even when its Launcher has been quiet for longer than 15 minutes and
after the server restarts.

**Keeping boxes right**: the existing 5 s poll and re-apply in `mosaic/mod.rs` stay as they are.
A push channel from the box (status changes at once) is a later improvement, not needed for the
MVP.

**Versioning**: `GET box` carries `api` (1) and `capabilities` (`walls`, `sync`, `cec`,
`slideshow`, `audio`, `media`, …; the site's logo goes only to a box with `media`, the others
show "this box's version doesn't keep a logo yet"). The site's server sends only what a box says it can do and shows
"update this box" otherwise. Any change keeps the previous API version working for one release
(the server's existing rule for data formats). The box and server are released separately, so
both directions are tested with the previous release in CI.

**Updates** go through the Launcher's update channel like every product: product
`vesper-mosaic-display`, GitHub tag prefix `mosaic-display-v`, signed with the release keys, a
`launcher.d/vesper-mosaic-display.json` with the health URL `http://127.0.0.1:5558/api/v1/box`,
automatic rollback on a failed health check.

## 6a. Vesper and the embedded IDN Node

No machine installs the IDN Node as a separate program. The Vesper server and Vesper Mosaic
host it in their own process through IDN's supported API (`idn_node::host`, IDN
v0.3.8-Beta25, v0.4.40-Beta75 now; IDN's guide "Embedding the Node in a product"), each as the Node's
carrier (since 0.4: `Config::product` the release product `vesper` or `vesper-mosaic-display`,
`product_version`, `release_key` the automation key), so the Site Manager shows the Node as
carried by Vesper or Vesper Mosaic. A release it offers is refused
(`vesper_idn_host::refuse_host_release`): Vesper's own updater installs updates.

**How a program hosts it.**

- `Config::hosted(place)`: no Node API pages, no releases through IDN (IDN has no self-update
  since 0.4; Vesper's updates carry it), our own stderr and panic hook.
- **One Node per machine.** Before starting, `host::running_node()`; if a Node already runs (one
  someone installed by hand, or an earlier Launcher's not yet removed), the program connects to
  it as a client instead. `start` refuses with an error `host::already_running(&e)` recognises,
  before anything of the Node starts. A Vesper program never stops an installed `idn-node`
  service; the Launcher removes one it installed and offers to remove one it didn't
  ([§7](#7-launcher-the-display-box-role-and-migration)).
- The handle gives `clock()` (the site's PTP time; it also reaches `idn_open_protocol::node::clock`
  in the process), `site_address()`, `site_status()`, `enrollment()`, `stop()`.
- Linux service units gain `/run/idn-node` (a tmpfiles.d folder, root:idn 0770, in `ReadWritePaths=`;
  not `RuntimeDirectory=`, which re-owns an installed Node's socket), the service user in group `idn`, and
  `AmbientCapabilities=CAP_NET_BIND_SERVICE` (PTP ports 319/320). Windows: the installer creates
  the `idn` group and adds the installing user when IDN's own installer isn't there.

**What changes in Vesper:**

| Where | Today | With the embedded Node |
|---|---|---|
| `vesper-server/src/mosaic/node.rs` (`Node::connect("Vesper")`, `Nodes::own`) | A client of an installed Node | The server hosts the machine's Node (or is a client of a running one); the same fingerprint marks the Vesper machine |
| `mosaic/mod.rs` `sync_routers`, `wanted_routers`, `routers_list`, `same_routers` | Channels as routers on the installed Node | **Same purpose**: channels stay IDN routers, now in the server's own embedded Node (the Node's `routers` setting; `api::RouterSet` where our process needs it). `idn router --from-node` and the `routers` service are gone from IDN; nothing of ours may use them |
| `mosaic/node.rs` `send_media`, `transfer`; the logo rounds (`logo-a`/`logo-b`, `logo-<hash>`, the 15 s settle) | The logo via `media_send` to the display service | Done (N1): `PUT /api/v1/media/{name}` on the box ([§6](#6-management-protocol)), since both ends are ours; `logoState` (`onBox`, `failed`, `notKept`) is what the box's `GET media` says |
| `mosaic/node.rs` `apply`, `vesper-site/src/devices.rs` (`SiteCommand::Apply`, `node_addresses`, `node_report`) | Switching a box's display service, its address, its `<apps>` | Done (N1): the box's own API and its `site_address()`; the display-service switch (`PUT /mosaic/boxes/{machine}/service`, `MosaicServiceMode`, `serviceModeReported`) is gone. `apply` and `node_report` stay for the routers on the server's own Node, `node_addresses` as one of the addresses a box is tried at |
| `mosaic/client.rs` (`BoxApi`'s display-service `Client`), `MosaicBoxKind`, a box an admin added by hand, the Vesper-and-display-service conflict | Two box kinds | Done (N1): one kind, Vesper Mosaic, found through its Launcher's report |
| `vesper-launcher/src/idn_node.rs`, `config.rs` (`idn_dir`, `idn_node_unit`), `roles.rs` (`nodeInstall`, `nodeJoin`, `displayOn`, `displayOff`, `nodeUninstall`), `github.rs` (the `vesper-idn-node` template) | Installing and driving a separate Node | Removed (N2 in 0.2.0, the rest in N1); the Windows installer's uninstaller still removes an `idn-node\` folder an earlier version left |
| `vesper-releases/src/github.rs` (tag line `idn-node`, product `vesper-idn-node`), the server's release checker, Oriel's `updates.ts` label | The Node's release line | Removed; old `vesper-idn-node` packages in a site's channel are listed as retired and pruned |
| Packaging: `packaging/idn-node/build.sh`, `debian/vesper-idn-node.*`, `launcher.d/vesper-idn-node.json`, `packaging/windows/vesper-launcher.nsi`, `build-launcher.sh`, `launcher-task.ps1`, `smoke-test.sh`, `scripts/release.sh` | Building and shipping the Node programs | Removed; the Launcher's installer stops bundling `idn-node\` (its uninstaller still removes a folder left by an earlier version); the server's and the box's units gain the lines above |
| `vesper-server/src/gateways.rs` (`node::video::Processor`, `Format`) | Library enum types only | Stays |

**What it opens up later** (not in the MVP; each its own lane when wanted):

- **Shared memory on one machine** (both directions, read-write, when both accounts are in the
  `idn` group; `IDN_SHM_GROUP` picks another group, `off` limits it to one account): the server's
  outputs to IDN programs on the same box and back without the network, and a screen on the
  server machine itself fed without encoding. IDN hasn't lab-verified the Windows
  desktop-to-service direction yet.
- **Routers for the server's own sources** (e.g. a "Main program" router any receiver can follow).

**Consequences.** Every Vesper machine has the site's PTP time, so walls use it instead of
measured offsets. Receivers compatible with NDI® follow Mosaic channels by router name
`SITEHOST (Channel Main)`. A fault in the hosted Node is a fault in our process: the service
restarts as after any crash, and the Node's state lives in the program's state folder.

## 7. Launcher: the display box role and migration

**The role.** "Display box (Mosaic)" becomes: Vesper server stopped and disabled (unchanged);
`vesper-mosaic-display` installed (the "Add app" machinery: site channel, else GitHub); joined
with the site's code (the program's embedded Node joins); its service enabled and started (Linux: the system unit; Windows: a logon
task in the auto sign-in session, with the existing auto sign-in note). No `idn-node install`,
no `apps-display` settings. New steps in `roles.rs` (`mosaicInstall`, `mosaicJoin`, `mosaicOn`)
and their undo. As built (D4): the service is started before the join (`mosaicInstall`,
`mosaicOn`, `mosaicJoin`), and the join is `--idn-node client-only`, so it reaches the Node the
service hosts and never hosts one as root in the service's state folder; the machine ID goes to
the service as `VESPER_MACHINE_ID` in a drop-in; the undo (`mosaicOff`) stops and disables the
service and keeps the package. Details in `docs/LAUNCHER-PLAN.md`, "Roles act".

**Migrating existing IDN Node display boxes.** A Launcher that finds its display role applied the
old way (`nodeInstall`, `displayOn` in `roles.json`) reports `displayBox: "idn"`; Oriel shows
those boxes as "IDN display service (to be migrated)" with **Migrate** per box and for all.
Migration is an action queued for that Launcher. Since only one Node may run on a machine, the
installed Node goes before Vesper Mosaic starts its own:

1. Install `vesper-mosaic-display` (not started yet).
2. The site's server copies the box's screens (by connector name), settings, wall tiles and
   fallback into the box's entry (matched by machine ID).
3. Switch the IDN display service off (`apps-display=off`, `apps-display-boot=off`), which frees
   the DRM card, and uninstall the Node service the Launcher installed (`idn-node uninstall`,
   its state kept): a few seconds of black, which is why an admin chooses when.
4. Start Vesper Mosaic, which hosts the machine's Node and joins with the site's code
   (a new fingerprint); the site's server pushes the logo.
5. Once the box reports every screen `playing` (or the feeds it had), remove the old Node
   device from the site and the IDN Node package and programs the Launcher installed: Linux
   `apt-get remove vesper-idn-node` (its state folder kept for one release, then purged),
   Windows the `idn-node\` folder and its firewall rules.
6. If the new program isn't healthy within two minutes (before step 5): stop it, reinstall the
   Node service from its kept state, switch the display service back on, report
   `migrationFailed` with the reason.

A Node someone installed by hand (not by the Launcher) is never removed: the box's program
connects to it as a client, and Diagnostics reports it with the option to remove it.

Since there is no `vesper-idn-node` package any more, a site that still has Node boxes keeps the
last Launcher able to drive the Node (the migration's steps) for one release; the package itself
is no longer offered or updated. A presentation server that had the bundled Node gets the same
removal through its Launcher once its server version hosts the Node itself (lane E1 below).

One release after migration ships, the site's server drops the display-service client (D12),
and an unmigrated box is listed with "migrate this box" only.

## 8. Diagnostics

Two reports, shown together:

- **IDN's network checks**: IDN's doctor library (`idn_open_protocol::doctor::run`, with
  `idn_ffmpeg::doctor::add` for decode), called in process by the Launcher and the server
  (`GET /api/v1/diagnostics/idn`, shown in Oriel's Diagnostics); its structured checks (group,
  status, explanation, fix) map into the report. In use since the IDN v0.3.8-Beta25 adoption: no
  `idn doctor` program or parser any more.
- **Vesper's own checks**, each product answering `GET /api/v1/diagnostics` on loopback with the
  same structure: sections, each with checks `{id, mark: ok|warn|fail, text, hint}`.

| Section | Checks |
|---|---|
| Launcher and updates | Channel reachable (site's server or GitHub), the last check and its error, signing keys present, the last update's outcome, rollback package kept, disk of the data and package folders |
| Server | Health and version, data folder writable and free space, the site (member, Site Manager running, devices offline), backups' age |
| Outputs and GPU | The wgpu adapter (hardware, not a software one), outputs `unavailable` / `error` and dropped frames, VA-API / D3D11VA decode available (`media::capabilities`), KMS: DRM master held / a desktop on the card, Windows: session 0 |
| Codex | Codex reachable from a show box, the writer's queue, the last write-through error, change log size |
| Display box | Enrolled and LAN certificate valid, last contact from the site's server and token accepted, each screen (connected, mode, receiving, fps, late, sync group and delay), fallback active, logo and slideshow on the box, CEC present |

The structure (`DiagReport` in `protocol`) is the same for both reports; IDN's structured
report maps into it. **The Launcher's Diagnostics page** shows "Vesper" and "Network (IDN)"
groups with one headline from the worst mark, and "Copy report" includes both, redacted as
now. **Vesper Site Manager**: Devices ▸ a machine ▸ Diagnostics asks that machine's Launcher for a run
(a queued action; the result comes back with its next report) and shows the same two groups; a
display box's own diagnostics are there too (Devices ▸ a display box ▸ Display machine).

## 9. Oriel: Screens ▸ Displays

Mostly unchanged (`DisplaysTab.svelte`, `WallsSection.svelte`, `mosaic.ts`): the grid, feeds,
channels, walls, logo, identify and test patterns work as before. Changes:

- A box's panel shows **Vesper Mosaic** and its version, or "IDN display service (to be
  migrated)" with **Migrate**.
- The display service switch (headless / desktop / off) goes for Vesper boxes; how the box
  drives its screens (KMS or windows) is shown, read-only.
- Per screen: **mode** (resolution and refresh from the screen's list), connected or not.
- **Power**: on / off per screen, box and group, and a weekly schedule *(with CEC)*.
- Signage channels: "offline slideshow" on or off per channel, and whether each box has it.
- "Other machines of the site" offers "Use as a display box" for machines with a Launcher (it
  queues the role change); others get the install instructions.
- The conflict notice goes (a machine's Launcher role decides); "Updates managed by Vesper" goes.
- Channels keep their "router" line (the router's name, for other receivers).

**Android displays (2027-01-01).** A TV or stick running our Android app is a device of the site
with IDN's display library, with no Launcher and no box API. The site's server finds it by asking
the site's other machines over the site's link for IDN's display service (`display.api`), at most
every 30 s each, and lists it as a box with `viaSite: true`. It drives it through that service
only: a source (or a channel, by its router), identify, a test pattern and a thumbnail; the
choice is kept in `mosaic.json` and given again when the display comes back. Walls, settings,
modes, sound, power, the logo and diagnostics are refused for it (`409`), and Oriel doesn't show
them. Away, it stays listed 15 minutes, as a box whose Launcher went quiet.

## 10. Platforms

- **x86-64 Linux (Ubuntu LTS)**: the reference box, an Intel or AMD mini PC with an iGPU
  (VA-API through `mesa-va-drivers` or `intel-media-va-driver`).
- **Windows 10/11 x86-64**: windows, auto sign-in, bundled FFmpeg, as the server.
- **aarch64 boards**: feasible in principle (wgpu on Mesa's Vulkan drivers, e.g. a Raspberry
  Pi 5's, or its GLES backend; KMS dumb buffers work on any KMS driver), but SpeedHQ decode is
  CPU work on small cores, the Pi 5 has no H.264 hardware decode (and no VA-API), and the
  readback path costs memory bandwidth those boards lack. **Recommended:** x86-64 first;
  aarch64 as a measured stage after the MVP (1080p60 SpeedHQ on a Pi 5 and an RK3588 board), an
  `arm64` `.deb` only once it holds that, never promised for 4K.

## 11. Risks

- **Readback cost at 4K** on small boxes: measure in the MVP; GPU-direct present is the fix.
- **Wall sync** uses the site's PTP clock from each box's embedded Node; tested on two real
  boxes before walls ship. Wi-Fi and busy switches remain the risk.
- **Frame hand-over vs vblank**: frames arrive early by the lead and are flipped at the vblank
  nearest `present_at`; two boxes can still differ by up to half a refresh (vblank phases aren't
  locked). Genlock is out of scope; the requirement is "within one refresh".
- **One Node per machine**: a hand-installed Node makes our program a client of it, with that
  Node's settings and version; Diagnostics shows it. Our program never stops it.
- **The Node in our process**: a Node fault restarts our service; IDN's fixes reach machines
  only with a Vesper release (we adopt IDN releases on the owner's word and ship them promptly).
- **Shared memory on Windows** (desktop to service) isn't lab-verified by IDN yet: not relied on
  until it is.
- **DRM master contention** during migration (the display service holds the card): the
  migration stops it first; the box reports when another program holds the card.
- **Re-implementing what IDN's display service had** (slideshow fallback, sound channel maps,
  reconnect caps): only what Mosaic's model uses is built; the rest is listed, not promised.
- **Two box kinds for a release** in the site's server: kept behind one client trait, removed one
  release later.
- **Windows unattended sessions** remain fragile (auto sign-in, updates logging out); the
  Launcher's logon task restarts the program, as today's display service needed.

## 12. Requests to the IDN maintainers

Black-box requests, from the public API and READMEs; nothing is patched or copied here. All
answered by IDN v0.3.8-Beta24, Beta25 and Beta26 (2026-11-28) except ARM:

1. ~~The doctor as a library API~~: `idn_open_protocol::doctor` (Beta24).
2. ~~Site time without a Node~~: the embedded Node gives the program the site clock
   (`Handle::clock()`, `node::clock`); wall sync never needed a Node.
3. ~~A synced frame's presentation instant~~: `present_at` / `present_site_us` on synced
   `VideoIn`/`AudioIn`, and `SyncConfig::with_lead` (Beta25).
4. ~~A device's address as the site sees it~~: `Handle::site_address()` (Beta25).
5. ~~Confirm token audiences~~: `app:` audiences with `aud.machine` are enforced;
   `TokenCheck::pinned()` refuses `*`-machine tokens (Beta25).
6. **aarch64 Linux**: skipped for now by the owner's choice, for the later ARM stage.
7. ~~Running the Node's core inside another program~~: `idn_node::host` with `Config::hosted`,
   routers inside the Node, shared memory across accounts in group `idn` (Beta25).
8. ~~Joining a site from the embedded Node~~: `Handle::set_site`, `join_with_code`,
   `leave_site`, `sites_found`, `search_sites`; token checks that follow the membership
   (`Handle::token_check`) (Beta26).
9. ~~Several sites~~: remembered sites (`Handle::sites`, `switch_site`, `forget_site`,
   `Config::auto_switch`, notices `site_switched`, `site_revoked`, `too_many_sites`;
   `trust::token::site_of`) (Beta27).
10. ~~A client holding the auto-switch~~: `Node::sites`, `hold_site` / `release_site`,
    `notices_since` for a program that is the Node's client (Beta28).

## 13. Owner decisions (2026-11-28)

All taken as recommended unless noted.

1. **Separate program:** `vesper-mosaic-display`, smaller, fewer dependencies, updated on its own.
2. **Migration of existing IDN Node boxes:** only when an admin presses Migrate (per box or all); it
   blacks the screen for a few seconds. Legacy boxes stay manageable for one release.
3. **Signage on boxes:** rendered channels plus a pushed fallback slideshow; full local signage
   playback only if a real site needs it.
4. **FFmpeg on display boxes:** yes, decoders only (system FFmpeg on Linux, bundled LGPL build on
   Windows), for NDI|HX cameras and VA-API; SpeedHQ needs none.
5. **ARM boards:** later, measured, 1080p only; x86-64 mini PCs are the recommended hardware. (The
   IDN library skips aarch64 for now too.)
6. **Windows display boxes** need auto sign-in (Windows shows no picture from a service): accepted
   and documented; Linux is the recommended display box.
7. **CEC:** Linux only, after the MVP, with a USB-CEC adapter documented for boxes without CEC;
   DPMS off/on everywhere.
8. **Ports:** 5557 (HTTPS, network) and 5558 (loopback), next to the server's 5555 and the
   Launcher's 5556.
9. **Channels for third-party receivers:** Mosaic channels are IDN routers in the embedded Node, so
   any receiver compatible with NDI® can follow a channel by name.
10. **Embed the Node's core:** yes. The server and each display box host the Node through
    `idn_node::host` (one Node per machine: if an installed Node runs, connect to it as a client).
    No separate IDN Node installer.
11. **Machines that still have a separately installed Node:** the Launcher removes what it
    installed; a Node someone installed by hand is left alone, reported in Diagnostics, and used as
    a client instead of starting our own.
12. **Diagnostics:** the IDN doctor library (IDN v0.3.8-Beta24 and later) plus Vesper's own checks.
13. **No migration (2026-11-29):** display boxes with a separately installed IDN Node were never
    deployed, so decision 2 and lane D7 are dropped. The old display-service client and the
    Launcher's Node-box code go at once (lane N1, which absorbs D12); N2 shipped in 0.2.0.

## 14. Build order

Lane sizes in agent-minutes; at most four lanes run at once.

**MVP: a box joins, shows one source full screen on KMS, managed from Oriel.**

| Lane | Work | Size |
|---|---|---|
| D1 | Split `crates/displays` out of the server (`displays.rs`, `displays/window.rs`); the tile crop and blend maths into `output`; `protocol::mosaic_box` types. Server tests unchanged | 50–70 |
| D2 (after D1, E1) | `crates/vesper-mosaic-display`: the embedded Node (E1's module) and `join`, pinned tokens, state folder and `screens.json`, `Kms` screens, one `LiveInput` per source through `render` to KMS, fit / rotation / overscan, the box API (state, feed, settings, thumbnail) with tokens, loopback health; `.deb` with its systemd unit; the latency measurement | 80–90 |
| E1 (first, with D1) | Embed the Node in the server: a shared hosting module (`idn_node::host`, `Config::hosted`, `running_node` → client, `already_running`), the server's fingerprint and routers on its own Node, units (`RuntimeDirectory`, group `idn`, `CAP_NET_BIND_SERVICE`), the Windows group, a Diagnostics line for a hand-installed Node | 70–90 |
| D3 (after D1, E1, with D2) | Site's server: `mosaic/client.rs` behind a trait with a Vesper box backend, audience `app:vesper-mosaic-display`, the Launcher report's `mosaicDisplay`, the box's `site_address()`, boxes keyed by machine ID; channels as routers on the server's embedded Node; logo through `PUT media/`; Oriel's box panel (product, version, mode per screen) | 80–90 |
| D4 (after D2) | Launcher: the display role installs and joins Vesper Mosaic (`roles.rs` steps), `launcher.d` product, release tag prefix in `scripts/release.sh`; end-to-end test with fakes | 60–80 |

**Then**, in this order (some in parallel):

| Lane | Work | Size |
|---|---|---|
| D5 | Walls: one-box tiles with `FlipPair`, linked boxes with `sync/1` on the site clock, `with_lead` and flips at `present_at`, sync health; two-box test on real hardware | 70–90 |
| D6 | Fallback (hold → logo → black), identify, test patterns, audio out | 60–80 |
| ~~D7~~ | Dropped (decision 13): no separately installed IDN Node boxes exist | — |
| D8 | Diagnostics: `DiagReport`, each product's checks, the box's section; builds on the doctor integration that came with the Beta25 adoption | 40–60 |
| N1 | Remove the old IDN display-service path everywhere (absorbs D12): server `media_send` logo rounds, the display-service switch, conflicts, `node_addresses`/`node_report`, the `BoxApi` display-service backend; the Launcher's remaining Node-box code; protocol fields and Oriel's notes that go (routers stay, on the embedded Node) | 60–80 |
| N2 | Done in 0.2.0 (lane N-rel): no separate Node in the Launcher and releases | — |
| D9 | Signage fallback slideshow (server renders stills per box size, pushes, box plays them) | 60–90 |
| D10 | Power: DPMS, Linux CEC, Oriel power and schedule | 40–60 |
| D11 | Windows box (windows, logon task, installer, bundled FFmpeg) | 60–90 |
| ~~D12~~ | Folded into N1 (decision 13) | — |
| D13 | aarch64 measurement and, if it holds, an `arm64` package | 40–60 |

Status (2026-11-29): E1, D1–D4 and N2 shipped in 0.2.0; N1 done after it. D11 (Windows box)
built, cross-compiled and untested on Windows (`docs/MOSAIC-WINDOWS-TEST.md`). D5, D6 and D8 merged.
Left: D9, D10, D13 (D7 and D12 dropped by decision 13).
