# Architecture (draft)

**Vesper** is the product family. The headless render/playout server is **Vesper** (crate `vesper-server`, binary `vesper`) and the control app is **Vesper Oriel** (short "Oriel" in its window and menus). Future products join the family as "Vesper <name>". Don't use "ProPresenter" in product names.

## Goals

- **Split server and control UI.** A headless render/playout server, plus one or more control apps connected over the network. Both can also run on the same machine.
- **Server on Linux first, Windows supported** (decided 2026-11-18). Linux (Ubuntu LTS, x86_64) is the primary target: VA-API hardware video, `apt`-managed dependencies, systemd. A Windows server must also work for churches where Linux isn't an option (wgpu supports D3D12). Either way it must run on a box with no keyboard, mouse or monitor attached. Every UI runs on Windows and Linux.
- **Multiple outputs.** Each output can go to the network (IDN Open Protocol, compatible with NDI®), a physically attached display, or both.
- **Network video in and out.** Network sources can be used as layers. Every screen can be sent over the network. The one network video transport is IDN Open Protocol, an open implementation compatible with NDI®; no proprietary runtime is used.
- **Familiar workflow.** The control UI follows ProPresenter's layout and workflow closely: library, playlist, slide grid, preview/live, layers, looks, stage display. Icons and artwork are our own.
- **Easy to hand out.** Churches get an installer, a data folder that's simple to back up, and nothing to configure by hand.
- **Imports ProPresenter 7 libraries** so existing churches can switch.

## Components

```
┌────────────────────────┐        HTTP + WebSocket         ┌──────────────────────────────┐
│ Vesper Oriel (Tauri)   │ ◄──────────────────────────────► │ Vesper (Rust daemon)         │
│  Win / Mac / Linux     │        mDNS discovery            │  library + show state        │
│  ProPresenter-style UI │                                  │  render engine (wgpu)        │
└────────────────────────┘                                  │  outputs: IDN / display      │
┌────────────────────────┐                                  │  inputs:  IDN / media files  │
│ browser (tablet/phone) │ ◄──── same API, served by ─────► │  API (axum)                  │
│ remote / stage view    │       the server itself          └──────────────────────────────┘
└────────────────────────┘
```

Rust workspace crates:

| Crate        | Role |
|--------------|------|
| `model`      | Our own data model (presentations, slides, playlists, themes, looks, screens). Serde types shared by everything. Linked themes (`theme_link`): slides that follow a theme's template slide with per-property overrides, resolved by the server whenever the theme changes (`docs/THEMES-PLAN.md`). |
| `protocol`   | API request/response/event types. TypeScript types are generated from these for the UI. |
| `vesper-server` | Vesper, the daemon (binary `vesper`): the show actor, API (`src/api/`, one module per area with its own routes), mDNS. Re-exports `vesper-codex` as `codex` (with `data`, `store`) and adds the server's side of it in `src/codex/`: the `/api/v1/codex` routes and write-through middleware, the `codex::Server`/`codex::Show` implementations and the content writes it plans, presence over the box-to-Codex link. |
| `vesper-show` | The show as control and the display both know it: the show state, its commands and what a screen plans from it (`show`, `timers`, `live`, `stage`, `playout`, `signage`), the documents a display needs for a state (`bundle`, checked against the full ones by `shadow`), and the words of their connection (`wire`). Plays and draws nothing. |
| `vesper-display` | The display side of the server: players, the mixer, the screens' renderer (`engine`) and outputs, captions, following the show states control sends (`follow`); it lends the screens' pictures and the program sound to the other programs (`lent`). It can't reach the server's state: `vesper-server` depends on it, never the other way (`docs/DISPLAY-PROGRAM-DESIGN.md`). |
| `vesper-codex` | Vesper Codex, the content store (one per server; several per site, `site_codexes`): loading the data folder (`data`) and atomic document writes (`store`), collections and the one serialized writer, change logs and trash, the media library (IDN's), uploads and the media worker, search, settings backups, encrypted exports, migrations, the box-to-Codex link, show boxes' mirrors, adopt, write-through. Reaches the server only through two traits: `codex::Server` (the server's state) and `codex::Show` (the show actor). |
| `vesper-desk` | Vesper Cantor's sound desk (re-exported by `vesper-server` as `cantor`): IDN's mixing engine with its settings, recordings, markers, what it gives the site's phones (in-ear mixes, talkback, the in-ear packs a browser sets), and control surfaces, its `/cantor` routes and sockets, and the table of what each request needs of whoever asks. Reaches the server only through the trait `Host` (the site, Vesper's sound, the media library, telling people); the server's side is `src/desk.rs` and `src/api/cantor.rs`; `src/api/passing.rs` checks who asks and passes each request on. `serve` and `client` are the two ends of the desk as a program of its own (`docs/PROGRAMS-PLAN.md`). Depends on neither the Codex, the site nor `render`. |
| `vesper-switcher` | Vesper Transept, the livestream switcher (re-exported by `vesper-server` as `switcher`): IDN's `idn-switcher` engine with its cameras, scenes, titles, rundowns and captions (`transept`), the stream's sound, the streams and the recording, the preview video, its `/transept` routes and sockets, and the table of what each request needs of whoever asks; and, with or without Transept, recording and streaming a Vesper screen (`gateways`, `/streaming` and `/recording`), from what the display lends. Reaches the server only through the trait `Host` (finding sources, the GPU device, Vesper's screens and sound, the library, the sound desk); the server's side is `RemoteHost` in the switcher program (`src/programs/switcher.rs`), `TranseptHost` with `--one-process` (`src/transept_host.rs`), and `src/api/transept.rs`. A program of its own (`docs/SWITCHER-PROGRAM-DESIGN.md`). Depends on neither the Codex, the site nor `render`. |
| `vesper-site` | The server's site (re-exported by `vesper-server` as `site`, its `auth` as `auth`): its IDN Site Manager as a module, joins, devices, users, paired clients' keys, the site's phones (`phones`: paired once, for every program; protocol README, "The site's phones"), who a request comes from, the `/api/v1/site` routes. |
| `vesper-programs` | The server as several programs (`docs/PROGRAMS-PLAN.md`): the starter (starts them, starts a crashed one again, stops them in order, one log, no orphans), a program's side of it (`Duty`), and the private connection between them (HTTP on a Unix socket, or loopback on Windows, with a key made at each start). `vesper` is the starter; `vesper --role node` hosts the machine's IDN Node, `vesper --role desk` is Cantor's sound desk, `vesper --role display` is everything seen and heard, `vesper --role switcher` is Transept with its streams and recordings and those of the screens (it runs with Transept off too, without engine and GPU device), `vesper --role control` is everything else. A service that is turned off (Screens, Cantor, Transept) has its program not run at all: `vesper-server/src/services.rs`, and `vesper services` on the command line (`services_cli.rs`). What the programs do is in `vesper-server` (`src/programs/`: the node program's service, and `RemoteNode`, which is that Node for the control program; the desk program's service with what it needs of control, `RemoteHost`, and what control answers it; the switcher program's the same way; `src/desk_link.rs` and `src/switcher_link.rs` are the desk and the switcher for control, in its process or not) The starter also gives every program the timeline's zero point (`audio::set_epoch`). |
| `vesper-clock` | The clock Vesper's programs share: an `Instant` as nanoseconds of the machine's monotonic clock and back (with serde forms), and starting points for counters that never repeat after a restart. |
| `vesper-idn-host` | The machine's IDN Node for a Vesper program (`docs/MOSAIC-DISPLAY-PLAN.md` §6a): hosted in the program's own process (the server: its node program) (`idn_node::host`, `Config::hosted`, state in `<data>/idn-node`), or a client of a Node already running; `--idn-node client-only` never hosts. Used by the server (Mosaic's own Node, `SiteStatus.idnNode`) and Vesper Mosaic; a crate of its own so the display program needn't take the site's crates. |
| `vesper-core` | What the server's crates share: API errors as HTTP responses, request/response helpers, document revisions (`ConfigError`, `check_revision`), atomic file writes, free disk space, QR codes, IDN's refusals as API errors. |
| `output`     | Frame sinks: IDN Open Protocol (compatible with NDI®; compiled in, see Licensing), PNG, ffmpeg pipe, OMT (`idn-omt`, compiled in); live IDN and OMT inputs; the tile maths on CPU frames (`tile`: crop, scale, Edge Blend ramps, a video wall tile's crop). A verification receiver and the `idn_*` probe tools. |
| `displays`   | Physical displays, split out of the server for it and the planned display box program (`docs/MOSAIC-DISPLAY-PLAN.md`): display sources (`Kms` on Linux, borderless `WindowDisplays`, `FakeDisplays`, `NoDisplays`), Fill/Key flip pairs (`FlipPair`), the hot-plug `watch` and identify labels. Depends on `model`, `output` and `render` only; what it needs of the program (its outputs, what to rebuild on a change) comes through its `Host` trait. The server re-exports it as `displays` and keeps the `--displays` choice and the API around it. |
| `pro-import` | Reads ProPresenter 7 files (`.pro`, playlists, `.probundle`) via protobuf (prost) and converts them into `model`; `pick` chooses what Oriel's Import ▸ ProPresenter Library… sends (sections, what the picked documents use, media files on the computer). |
| `vesper-package` | The Vesper package format (a zip of `vesper-package.json`, documents and media): entry names, the writer, SHA-256 helpers. Light: used by `vesper-codex` and by Oriel's native side, which packages a ProPresenter library itself. |
| `vesper-controllers` | Stream Decks (USB HID, key images drawn in Inter) and MIDI controllers (inputs, pad lights) for the desktop apps' Settings ▸ Controllers: device threads and a snapshot, events out through the shell's `emit`. No Tauri: Oriel's and Transept's shells wrap it in the same commands. |
| `render`     | Headless wgpu renderer: layers, slides, still media and video frames (YUV → RGB on the GPU), per-layer transitions → premultiplied sRGB RGBA8 frames, with async readback per screen. |
| `media`      | Video and sound decoding through IDN's `idn-ffmpeg` `media` module (system FFmpeg, GPU first): one player per video over IDN's decode-ahead `VideoReader` with nearest-frame selection, media clocks, video thumbnails; sound read through IDN's `AudioReader` (48 kHz float) into lock-free rings. |
| `audio`      | The program audio bus: mixer (gain, equal-power fades, channel routing, soft clip, meters), one engine thread that drives the output (a sound card through IDN's `idn-audio`: ALSA over the system `libasound` on Linux, WASAPI on Windows; or a null output that keeps time), program-audio taps for network outputs, and live audio inputs (`capture`: a capture device through `idn-audio`'s `Capture`, kept open and reopened when it comes back, fed to the bus with a 15 ms cushion beyond the block being mixed). |
| `apps/oriel` | Vesper Oriel: Tauri v2 app, Rust shell plus a Svelte 5 frontend. Talks to the server **only** through the public API. |
| `apps/site-manager` | Vesper Site Manager: looks after the site (its machines, PCs, users, security, Codex and collections, backups, updates, remote access, first-time setup) over the public API. Tauri v2, Svelte 5, with its own installers and version; a product in the Launcher. The same build is served to browsers by the server at `/admin/`, and its second page, the musicians' in-ear mix (`src/mix/`), at `/mix/`. |
| `apps/transept` | Vesper Transept: the livestream switcher's control app (Tauri v2, Svelte 5), a remote control for the switcher engine in the Vesper server (`/api/v1/transept`), in Oriel's look. Its own installers and version; a product in the Launcher. |
| `apps/cantor` | Vesper Cantor: the sound desk's control app (Tauri v2, Svelte 5), a remote control for the desk engine in the Vesper server (`/api/v1/cantor`), in Oriel's look. Its own installers and version; a product in the Launcher. |
| `packages/ui`, `packages/client` | What the Vesper apps share (npm workspaces, root `package.json`; built from source with each app): `@vesper/ui` (the look: components, tokens, fonts) and `@vesper/client` (REST, event socket, show state, previews, keys, pairing; `@vesper/client/controllers`: the Stream Deck and MIDI mapping model). |

The server's crates: `vesper-core` ← `vesper-site` ← `vesper-codex` ← `vesper-show` ←
`vesper-display` ← `vesper-server`, and beside them `vesper-core` ← `vesper-desk`, `vesper-switcher` ←
`vesper-server`. Displays:
`model`, `output`, `render` ← `displays` ← `vesper-display` (and the display box program to come).

The control app contains no show logic. Anything it can do, a browser, a Stream Deck/Companion module or a script can do through the same API.

### Moving the Codex into its own crate (done, 2026-11-24)

`vesper-server/src/codex/` was about 23 000 of the server's 54 000 lines. It moves into
`crates/vesper-codex` (package `vesper-codex`), so the graph becomes `vesper-core` ←
`vesper-site` ← `vesper-codex` ← `vesper-server`. No behaviour, wire or binding changes; the
server re-exports the crate as `codex` (and `data`, `store`), so paths such as
`vesper_server::codex::library` keep working. Every `crate::…` the Codex used, and what happens
to it:

| Server part the Codex used | Decision |
|---|---|
| `data` (collection content, `ShowData`, loading, `kind_dir`, `COLLECTION_KINDS`) | **Moves with the Codex.** It already depends on the Codex's media library and relink rules; `codex::load` builds `ShowData`. Re-exported as `crate::data`. |
| `store` (atomic document writes) | **Moves with the Codex** (it needs `data::kind_dir`; `config` still uses it for box documents). Re-exported as `crate::store`. |
| `config::{ConfigError, revision}` | Already `vesper_core::change`. `config::check_revision` **moves down into `vesper-core`** (re-exported by `config`). |
| `auth`, `site`, `lock` | Already `vesper-site` / `vesper-core`: the crate depends on them. |
| `Shared` (the server's state) | **Becomes a trait**, `vesper_codex::Server`: the Codex's parts the server holds (writer, uploads, library, link, mirror, search, backups, exports, adopt, membership), the documents (`data`, `codex`, `set_codex`, `collection_content`), the site, auth and events, and a few hooks below. `Shared` implements it. |
| `actor::ShowHandle` | **Becomes a trait**, `vesper_codex::Show` (swap in a collection update, `reloadData`), implemented by `ShowHandle`. `actor::CollectionUpdate` **moves with the Codex** (re-exported by `actor`). |
| `content` (content edit plans) | Stays. `content::ChangeEvent` **moves with the Codex** (`data`). The writer takes a finished plan; `Writer::content`/`docs` (which call `content::plan`/`showdocs::plan`) become a server-side extension trait, and restoring trashed content documents asks the server to plan their re-creation (`Server::recreate`). |
| `showdocs` (timers, messages, props, stage layouts) | Stays (as above). |
| `show::ShowState` (what is live, for the `liveShow` refusal) | Stays: `writer::live_items` moves to the server (`Server::live_items`). |
| `presence` | Stays, with `codex::site_presence` (presence and edit locks over the box-to-Codex link are presence's logic). The link and the mirror reach it through `Server::presence_serve` / `presence_pushed`; the message kinds move to the crate. |
| `api` (`AppState`, the route handlers, the request's caller) | **Stays as thin glue**: the `/api/v1/codex` route handlers (`codex/api.rs`, backups', exports' and adopt's routes) and the write-through middleware layer stay in the server. `api::Forwarded` **moves with the Codex**; the caller's forwarded collection is `Server::forwarded_collection`. |
| `thumbs::QUALITY` | **Moves with the Codex** (`blobs`, beside `THUMB_WIDTH`); `thumbs` re-exports it. |

Stages, each its own commit, each building and passing the tests: (1) in place, the Codex reaches
the server only through the traits above and the route handlers move out of its modules; (2) the
files move into the new crate (`git mv`); (3) documents. What stayed in the server is listed in
the table above (the `vesper-server` row): about 2 600 lines of glue in `src/codex/`.

## Server

### Show state
The server is authoritative. It holds what is live on each layer of each screen, along with timers, messages and the active look. Clients send commands, such as `trigger slide`, `clear layer` or `set look`. The server applies each command and broadcasts the resulting state change over WebSocket to every connected client. Any number of operators can be connected at once.

### Rendering
- A **screen** is a canvas with a fixed resolution and frame rate, for example Audience 1920×1080@30, Stage 1920×1080@30, or Lower Third key+fill.
- Each screen is composited from **layers**, bottom to top: video input, media, slide, announcements, props, messages. A **look** decides which layers appear on which screen.
- Compositing uses **wgpu**, offscreen and GPU-accelerated (Vulkan via Mesa RADV on the reference hardware). Text is laid out with `cosmic-text`. Glyph coverage and the vector text outline are rasterized with swash, then shadow blur and compositing run on the GPU. Blending is in linear light; output frames are premultiplied sRGB RGBA8 (see `crates/render`).
- **Fonts**: the system's, `<data>/fonts`, and the fonts of the Codex's media library (IDN kind `font`, uploaded like media into its `Fonts` folder). Every box that renders takes the library's fonts in from the library's folder (the Codex box) or its cache, which keeps every font (show boxes, `pin_kinds`); nothing is installed into the operating system. A library face wins over a system face of the same family, weight and style, so every box renders a library font alike. When the library's fonts change, the font database is built again off the render thread and swapped in without a restart (`render::fonts`). `GET /api/v1/fonts/missing` tells, per box, the fonts a presentation or playlist uses that the box lacks (show boxes report theirs to the Codex box at each poll); Oriel marks them before a service.
- Transitions (cut, dissolve and so on) run on the GPU per layer.
- **Baseline hardware:** a Ryzen H-series iGPU (e.g. Radeon 680M/780M class). Many boxes will have a dedicated GPU. Without a GPU, wgpu falls back to a software renderer (lavapipe/WARP), which is for CI and testing only.
- **The drawer** (`src/drawer.rs`): thumbnails, the editor's pictures, exports and slideshow stills are drawn by a renderer and a thread of their own, on the process's one GPU device, in the gaps between the live screens' passes while something moves. The render thread draws only screens.
- **Control and the display** (`docs/DISPLAY-PROGRAM-DESIGN.md`): the show actor decides what is live and sends each show state over one ordered connection (JSON lines on a private socket, although both still run in one process); the display side opens the players, plays, draws and says when a state is on, what plays and how the screens are. The actor waits for nothing, so a video that opens slowly holds up no other command.
- **The bundle** (`vesper-show`, `bundle`): the show state with the documents it refers to and their resolved media paths, which is all the display gets. In debug builds and tests the **shadow check** (`shadow`) plans every screen from the full data and from the bundle and reports any difference; a test server fails when it stops with one. A new document kind that a plan reads must be added to the bundle.

### Check Ready
`POST /api/v1/playlists/{id}/ready-check` (`vesper-server/src/ready.rs`) says in plain sentences what would go wrong with a playlist in a service: its items, media, fonts and live inputs, this server's outputs, the site's display boxes, the free disk space and the backups. It reads state the server keeps already, opens no video source and shows nothing on a screen; each part is given at most 1.5 s. It runs in the control program and asks the display program only for the network sources it sees; while the display program is away, that is said in place of its outputs.

### Outputs (per screen, many-to-many)
- **IDN Open Protocol sender (compatible with NDI®).** The only network video transport. Frames are read back from the GPU as premultiplied RGBA and handed to IDN Open Protocol, a separate, open-source (MIT/Apache-2.0) Rust library compiled into the server: there is no runtime to install. An output binding with transport `idn` (`{ "type": "idn", "sourceName", "groups" }`) appears to compatible receivers as `"HOST (sourceName)"`, with embedded program audio. Each screen can have several. Source names are unique among the server's IDN outputs. Details: `crates/output/README.md`; manual checks against third-party gear: `docs/INTEROP-CHECKLIST.md`. NDI® is a registered trademark of Vizrt NDI AB; neither this project nor the library is affiliated with or endorsed by Vizrt.
  - **Capacity today:** the library encodes in software, about **1.8 CPU cores per 1080p30 stream**. Plan on about **2 outputs per mini PC** until the library's encoder improvements land; measure with `cargo run --release -p output --example idn_soak`.
  - **Migration (schema 2):** bindings stored with the official-runtime transport `ndi` (schema 1, as older importers wrote them) are migrated to `idn` with the same source name and groups when the server loads them; see `model::migrate`. The file on disk is rewritten only when an operator edits that output.
- **Physical display.** A screen shown full screen on a monitor or projector attached to the box (`{ "type": "display", "selector", "mode" }`; the box's displays: `GET /api/v1/displays`). See `docs/DISPLAY-OUTPUTS-PLAN.md`.
  - **Linux:** the server drives the displays itself with kernel mode setting (DRM dumb buffers, page flips at vertical blank, from the screen's CPU frame, so the shared GPU device isn't involved): no desktop, compositor or auto-login. The server must be the card's DRM master, so a display box runs `vesper-display.service` and no desktop session on that card. Hot-plug is polled every 2 s; an unplugged display's output is `unavailable` and restarts when it's back.
  - **Windows** (and Linux desktops): borderless fullscreen windows, still to come.
- **OMT (Open Media Transport).** An MIT-licensed, royalty-free network video protocol that vMix 29 and OBS support, through IDN's `idn-omt` crate (compiled in). Outputs are `OutputTransport::Omt` bindings beside IDN ones; OMT sources are live sources named `omt:…` on the video-input layer and in fills. See `docs/OMT-PLAN.md`.
- **Recording and streaming** (batch 13, `docs/RECORD-STREAM-PLAN.md`): a screen with the program audio recorded to MP4/MKV in the data folder and streamed to RTMP(S) and SRT targets through IDN's gateway (`idn-ffmpeg`, the GPU's encoders), keys kept on the box. It runs in the switcher program (`vesper-switcher`'s `gateways`): when the display crashes the same file and stream go on, with the last picture and silence until it is back.
- **Later:** Blackmagic DeckLink SDI.

**Deployment decision:** boxes that drive physical outputs run the server as a system service that drives the displays directly (`vesper-display.service`, kernel mode setting, no desktop). Network-only (IDN/OMT) boxes run it as a plain systemd service (`vesper.service`). The server user must be in the `render` and `video` groups (GPU access).

### Inputs
- **Media files:** video, images and audio. Video decodes through **FFmpeg from Ubuntu's `apt`** (a package dependency, never bundled), with **VA-API hardware decode** on AMD/Intel and software fallback. Frames are uploaded to wgpu textures. See *Media dependency policy*.
- **Network video receiver (IDN Open Protocol):** any compatible source on the network can be used as a video input layer (planned; today the receiver is used for verification only).
- **Audio:** media audio (video soundtracks, the audio layer) and live audio inputs (the machine's capture devices, turned on and off by slide and macro actions; about 40 ms from microphone to speaker) are mixed at 48 kHz and sent to a local sound card (IDN's `idn-audio`, which corrects the card's clock drift and reports when each block is heard and the card's health; on Linux the server user must be in the `audio` group) and/or embedded in IDN outputs. Without a device a null output keeps the audio clock running. A video with sound follows the sound it plays (the audio output position is its clock), so picture and sound stay within a frame.

### Transept (switcher engine)
Vesper Transept, the livestream switcher, runs in the Vesper server's **switcher program** when the
box's Transept setting is on (`machine/transept.json`, `PUT /api/v1/transept`; with `--one-process` in
the server itself), so a stream and a recording go on while another program restarts: it owns IDN's
`idn-switcher` engine (`idn_switcher::Switcher`, a git dependency at the same tag as the other IDN
crates) through the crate `vesper-switcher`, which has its routes too; the server checks who asks
(`src/api/passing.rs`) and passes each request on. The first
stage is **PTZ cameras** only: cameras kept on the box (name, model `generic` or `ptzOptics`, an
IDN or NDI®-compatible network source, network or VISCA control, preset names 1–16), each an input
of the engine with its control set; moves, zoom, auto and manual focus, home, preset recall and
store go through `Switcher::ptz`. Camera status (`online`, `unreachable` with the last error, the
last VISCA reply, the preset being moved to) comes from what was sent and from the engine's state
(`inputs[].camera`'s `reply` and `answering`, read by a watcher thread) and is sent as
`transeptChanged`. Moving cameras is an operator's, setting them up an admin's. The engine's
program output isn't announced yet (`SwitcherConfig::publish_program = false`); it runs at 1280 × 720
on the CPU for now, since the renderer owns the process's one wgpu device (a later stage hands
the engine that device). The Transept UI (`apps/transept`) and the later stages (program and
preview, scenes, streams and recording, captions, a vertical mix) are planned in
`docs/TRANSEPT-PLAN.md`.

### Cantor (mixing desk)
Vesper Cantor, the mixing desk, runs in the Vesper server's **desk program** when the box's Cantor setting is
on (`machine/cantor.json`, `PUT /api/v1/cantor`; with `--one-process` in the server itself): it owns IDN's mixing engine
(`idn_mixer::Console`, a git dependency at the same tag) in the crate `vesper-desk`, with its
routes; the server checks who asks (`src/api/passing.rs`) and passes each request on. The desk's own files (its settings, snapshots, presets) are the
engine's, in `machine/cantor/`; Vesper keeps the setting and each snapshot's recall fade. The
engine's commands pass through a typed allow-list with the role each needs (operators mix,
admins set up); `cantorChanged` events follow the engine's changes; meters go out on a binary
socket. Vesper's program sound is fed into the desk in process (the pair "Vesper", channels
31–32). What the desk reports as wrong (`vesper-desk`'s `alerts`: a recording that stopped by itself,
the disk for recordings getting full, its files not saved, a failed plugin) is in Cantor's status, which Cantor | Live shows on every
page; a stopped recording is also a notice to every client. Plugins run in IDN's plugin host, a process of its own that is `vesper` itself (`vesper --idn-helper idn-plugin-host`, `docs/PACKAGING.md`). The plan:
`docs/CANTOR-PLAN.md`.

### Transcripts of recordings
A sound or desk recording in the media library is written out as text when a person asks
(`vesper-server/src/transcripts.rs`, `/api/v1/transcripts`): IDN's library keeps the jobs and the
transcripts, IDN's transcriber runs whisper in the captions worker (a child of the control program,
lowest priority, CPU only: never in the desk program), and Vesper holds its sound back while a
service is on, the desk or a screen records, or live captions listen (what the other programs said
last, also while one is away). The apps share `TranscriptDialog` (`packages/ui`) and its data
(`packages/client`).

### Storage
Everything lives in one data folder on the server. To back up a church, copy that folder.
Storage is plain JSON: one file per document (`<kind>` is the camelCase document kind), each
written atomically (temporary file, fsync, rename; `store::apply` for batches) and migrated with
`model::migrate` on load. A document written by a newer schema is never overwritten. Search uses
an in-memory index; there is no database.

```
data/
  portable/<kind>/<id>.json   box documents: screens, looks, show settings, masks, video and
                              audio inputs
  machine/<kind>/<id>.json    machine-local documents: output and input bindings, media root
                              bindings, audio device, font substitutions
  machine/server.json         server ID + name; clients.json only while clients paired before
                              site keys haven't swapped their old credential (token hashes only)
  machine/transept.json       Vesper Transept: the setting, the PTZ cameras and the rest of
                              the box's Transept setup (its scenes made in the library and
                              its titles are collection documents)
  machine/transept-running.json  what is on air (destinations by ID, a recording, fade to
                              black; the screens' recording and streams), while it is: a
                              switcher that crashed goes live again
  machine/transept-server.json  what the switcher program starts with while control is away
                              (the library's scenes and titles, names; never a key)
  machine/cantor.json         Vesper Cantor: the setting and the snapshots' recall fades
  machine/cantor-recording-stopped.json  the warning of a Cantor recording that stopped by
                              itself, until somebody puts it aside (never in a backup)
  machine/cantor-running.json what runs on the desk that ends with it (a recording, a
                              soundcheck), while it does: a desk that crashed records on
  machine/cantor-server.json  what the desk program starts with while control is away
  machine/cantor/             the Cantor desk's own files (the engine's settings, snapshots,
                              presets); in a settings backup bundled into cantor.json's item
  machine/codex.json          this box's Codex role (host / client / dormant), its active
                              collection, the Codex it follows, and (on a show box) its own
                              Codex's dormant collection
  machine/codex-member/       the Codex's own identity in its site (on the Codex box; never
                              in a settings backup)
  machine/cloud-restore.json  while a lost server's media still comes back from the cloud
                              copies: what is left to do (no passphrase, no sign-in; one typed
                              in setup, or Google's, is in cloud-restore-sign-in.json (0600) until the site
                              has it again, right after the restart)
  machine/codex-export.json   scheduled Codex exports' settings (folder, time, retention);
                              codex-export-passphrase beside it: their stored passphrase (0600;
                              never answered back, never in a snapshot or an export)
  machine/site-manager/       the site's IDN Site Manager (site CA key, devices, users, named API
                              keys, its audit) on the site's server; site.json + site-audit.jsonl
                              beside it; acknowledged.json: the alerts somebody acknowledged
  machine/site-member/        this server's identity as a machine of another server's site
                              (while it is in one)
  codex/                      only on the Codex box (the site's server): the site's Codex
    codex.json                {schemaVersion, id, createdAt}
    cloud-library.json        the media library kept in the cloud: on or off, which storage location
                              (`codex::cloud_library`, `docs/CLOUD-LIBRARY-PLAN.md`)
    collections/<id>/collection.json        one collection (per campus, ministry or room)
    collections/<id>/portable/<kind>/...    its documents: presentations, libraries (shelves),
                                            playlists, themes, media assets, bins, media roots,
                                            global groups, timers, messages, props, macros,
                                            clear groups, stage layouts, Transept scenes
                                            and titles
    collections/<id>/history/<kind>/<id>/   earlier versions of presentations and playlists;
                                            a theme's, macro's or library's last 20 copies
                                            (themes' and libraries' restorable as versions)
    site-servers.json         on the site's server: the site's Vesper servers it has heard from
                              (ID and name), to choose from for "Keep downloaded"
    bin-sets.json             the bins' record: each collection's, folder's and bin's set
    trash/ trash.jsonl        deleted documents (30 days), with what a delete moved out
    library/                  the Codex's media library: IDN's site media library (items with
                              lasting IDs and SHA-256s, a folder per collection), served to the
                              site's machines; media assets refer to items as {id, sha256}
    media/<sha256>.<ext>      the old managed media store (moved into library/ at start)
    backups/                  settings backups: a set per product and machine (each box's
                              settings, each Oriel's preferences), snapshots, blobs by SHA-256
    exports/                  scheduled encrypted exports' default folder (the admin sets
                              another: a USB drive, a NAS mount)
  codex-cache/                on a show box (a machine of a site whose server hosts the Codex):
    collections/<id>/         its copy of the collection it shows (documents byte for byte,
                              state.json {codexId, seq})
    media/                    IDN's library cache: the media its playlists and bins use, and
                              what was triggered (size-capped, 32 GiB by default)
  reports/                    CCLI song usage; when things were last live here (last-used.jsonl);
                              the days each playlist was used here (playlist-use.jsonl)
  codex-import/               uploaded Codex exports waiting for their import (an hour)
  codex-packages/             Vesper packages made for download and uploaded for import (an
                              hour), and their staging while one is applied
  export-spool/               slide exports (PDF, image zips) while they are written and sent
                              (removed once sent; cleared at start)
  fonts/                      extra fonts (optional)
  cache/thumbnails/           generated slide thumbnails (safe to delete)
```

A standalone install from before Codex (documents in `portable/`, media in `media/`, as
`pro-import` writes them) becomes its own Codex on first start: the collection kinds and `media/`
are moved into `codex/` by a resumable migration (`codex/migration.json`), into one collection
named after the server; the managed media then move into the Codex's media library (IDN's,
`codex/library/`) by a second resumable migration (`codex/library-migration.json`), which
rewrites the media assets' locations as library items. Old-layout documents that appear later in `portable/` move into the active
collection the same way at the next start or `reloadData`; a document is never moved over one
written by a newer schema. `pro-import` refuses to write into a data folder that has moved into
Codex (it would recreate the box's `portable/` and `machine/`, with its identity, site membership,
screens and looks): import into a fresh folder. See `docs/CODEX-PLAN.md`.

Media is uploaded through the API, so control machines never need shared drives. The media files
themselves are hosted by IDN (owner, 2026-11-22): the Codex box runs IDN's site media library and
the Codex refers to its items; IDN keeps the files, their SHA-256s, the probes and the trash, and
the Codex marks the items its documents use so they can't be deleted by accident. An imported PowerPoint
deck's own file is kept there too (folder `Originals`, IDN kind `document`, attached to the import's
first new picture with the role `original`), named by the presentation's `originalFile`, marked in
use like media, never listed as media; Oriel's Library shows it with Download (anyone) and Remove
(admins).

**Media bins on the library's sets** (`vesper_codex::bin_sets`): each manual bin of each
collection has a set in this Codex's own media library (the collection a top-level set, a bin
folder a set, a bin a set holding its items in order), kept from the bins after every write and
read back when an administrator changes a set in the library's own tools. The sets stay in this
Codex's library: nothing syncs them or the documents anywhere.

**Between Codexes, content moves only by hand** (owner, 2026-12-19): Library ▸ Send to… and
Open from… copy picked playlists, presentations or a collection as a Vesper package (with their
media) from one Codex into another, through the package import's collision rules. There is no
automatic sync between Codexes, campuses or sites. A folder's or bin's delete that moved its
contents records what moved where with its trash entry; the restore can put those back.

**Show boxes** (`codex::mirror`, `codex::link`): a server that joins a site whose server hosts the
Codex puts its own Codex to sleep (kept intact; leaving the site wakes it) and shows a copy of one
of the site's collections, kept in step over IDN's `channel/1` (the Codex pushes changes; the box
also polls; a resync compares SHA-256s). Media the box's playlists and bins use are copied to it
ahead of time through IDN's library cache; others when triggered. One rule (`codex::keep`) says
which come first: playlists dated from today to 14 days ahead (soonest first) and yesterday's, then
those marked "Keep downloaded" for this server, then those used on it in the last 14 days
(`playlist_use`), then the rest. A box with a small disk can keep only the first three and the bins
(`CodexConfig.keep: upcoming`; `all` by default); what is live or open on it stays too. A restore
brings files back in the same order, after an open playlist's. A server that hosts its Codex has
every file and removes none. Live output plays only from local
disk: a file not copied yet behaves like missing media. Content edits on a show box are written
through to the Codex (forwarded over the link as the client sent them, run there as a local REST
write; the box's copy takes the change before it answers); while the Codex can't be reached they
answer `503` and the show keeps playing. Uploads and Codex management go to the Codex box (a show
box answers them with `409 codexElsewhere` naming it).
A show box offers its settings to the Codex on the same backup schedule as the Codex box (daily,
after changes, on demand), and takes a restore an admin asks for on the Codex (the restore waits
in the Codex's queue; the Codex tells the box at once, and the box's 30 s poll is the fallback).
Searches beyond the box's own collection are asked of the Codex. Servers with Codex announce the
`codex` capability; `GET /api/v1/codex` says the box's role.

**Encrypted export** (`codex::export`, M13): the Codex's documents (every collection with its
change log) and its settings backups, plus on the site's server the Site Manager's folder (IDN's
own site backup inside: always in scheduled exports, in a manual one only when asked,
`includeSite`, off by default; owner, 2026-11-23), in one IDN backup file (`idn_open_protocol::backup`, kind
`vesper-codex`: Argon2id and ChaCha20-Poly1305 with a passphrase; no crypto of Vesper's own).
**Never media:** the media folder needs its own backup (a NAS copy of `codex/library/`); after
an import the media are found again by SHA-256 once their files are back. A manual export asks
its own passphrase and downloads the file; scheduled exports run nightly into a folder the admin
sets, with a passphrase the admin stored, keeping 7 nightly and 4 weekly by default. An import is
previewed first and applied with explicit choices (new collections added, existing ones replaced
only when asked, their current copy into the collection trash first); its site part is staged
and put in place by the Site Manager at the next start. Servers with it announce `codexExport`.

### API
The control protocol is specified for client authors in `crates/protocol/README.md`; its types (and the generated TypeScript bindings) live in the `protocol` crate.

- **REST** (axum) for CRUD on library, playlists, media and configuration.
- **WebSocket** for live state, commands, and low-res preview frames (JPEG at a few fps for preview/live monitors in the UI).
- **mDNS** (`_vesper._tcp`) so control apps find servers on the LAN automatically.
- **Auth:** pair a client to a server with a code shown on the server, or by a site admin's one-click approval (the same steps at every server; at a server that isn't the site's server the pairing is relayed to it, and the code it shows is one the site's Site Manager made for it, given only to a machine the site marked a pairing relay: the site's server marks its Vesper boxes itself, as they join and at its start, never other machines; see `crates/vesper-site/src/relays.rs`); the client gets a **named site API key** (audience `app:vesper`, scope `control`, 10 years, a browser's 1; revoking it in the site is the control) that works on every Vesper server of the site. A PC whose Vesper Launcher paired gets one key per app instead (`protocol::PcApp`: Oriel, Transept, Cantor; named `Oriel – <PC>`, `Transept – <PC>`, `Cantor – <PC>`, each at the PC's role), which the Launcher holds and hands to each app on that PC through its local API (`GET /launcher/v1/app-key/{app}`; the desktop apps' shared Tauri commands `launcher_app_key` / `launcher_app_key_reissue`, `LauncherKeys` in `@vesper/client`); a display box gets only its Launcher key, and Vesper Site Manager ▸ Devices shows one row per PC with each app's key. A key Vesper recorded as made for a pairing that is still unused a day after it was made is revoked; only recorded keys, never by name (owner, 2026-11-23: a key an admin named `Oriel – …` by hand is never touched). Every server checks keys locally on each REST request and WebSocket: the site's server with its Site Manager (`Handle::verify_token`), the others with their site membership (`TokenCheck::builder(..).membership(..)`), to which the site pushes revocations, so they hold offline. The site's device list marks the Codex's own membership `builtIn` (owner, 2026-11-23): Oriel lists it under the server, part of Vesper (never as a machine), with no remove button, and the server refuses removing it (`409`). People sign in only for the site's admin actions at access level `users`; running the show never needs a sign-in. Clients paired before keys swap their old credential for a key once, without pairing again. Church LANs aren't trusted networks.
- **Later:** a Bitfocus Companion module, and possibly a compatibility shim for the ProPresenter remote API so existing Stream Deck setups keep working.

## Control app (Vesper Oriel)

Tauri v2 with a web frontend. Installers are small (a few MB) and run on Windows, macOS and Linux. Windows and Linux PCs can be control machines whatever OS the server runs. The same frontend build can be served by the server to browsers for remote and stage-manager views.

The apps' frontends are npm workspaces (the repository's root `package.json`: `npm ci` there once
for all of them). Each app is in `apps/<name>`; what they share is in `packages/`, used from source
(Vite and svelte-check compile it with the app, nothing is built or published on its own):

- `@vesper/ui` (`packages/ui`): Oriel's look for every app: the Svelte components (Button, Dialog,
  Menu, Tabs, DataTable, …; `import { Button } from "@vesper/ui"`), `theme.css` (colour tokens,
  base styles; `import "@vesper/ui/theme.css"` first in each page's `main.ts`) and the bundled
  Inter fonts. Also the connect screen every desktop app starts on (`ConnectScreen`: the app
  hands it its `ServerLink`, its `Credentials`, its name and its mark).
- `@vesper/client` (`packages/client`): the server client: the REST client, the event socket
  (reconnect, resync, commands), the show-state store, previews, `Connection` (status, notices,
  heartbeat), and the link to a server (`ServerLink`: finding it, this computer's keys, pairing,
  sessions) with the connect screen's grouping logic. The app passes its own name
  (`clientName`, `appName`) and its own storage (`new Credentials({ prefix })`).
  **Through the site's link** (owner: all app traffic goes through IDN's link, the LAN
  included): for the site's server this PC's Vesper Launcher is linked to, `ServerLink` sends
  every request and socket to the Launcher's local proxy (`GET /launcher/v1/link`, the shell
  command `launcher_link`; `127.0.0.1:5559`), each connection a `vesper.api` stream over the
  Launcher's one link per PC (`crates/vesper-link-client`). On the site's own server PC there is
  no link: the proxy goes straight to that server on loopback (`vesper_link_client::here`,
  `protocol::PC_DOOR_PATH`), with the apps' keys as over the link. `ServerLink.address` is the
  server's own address (shown, remembered), `baseUrl` where requests go. While the link isn't
  up the connect screen waits ("Waiting for the Launcher's connection to <site>"); a PC paired
  before the link existed is asked to pair again. Other servers, the browser build and dev
  builds (stub server) keep direct addresses (`docs/REMOTE-ACCESS-PLAN.md`).
- The protocol types stay generated in `crates/protocol/bindings` (alias `$protocol` in each app's
  and package's Vite and TypeScript configs).

Each app's `npm run check` and `npx vitest run` also check and test the packages.

Main window layout, following ProPresenter: library/playlist sidebar | slide grid | preview + live + layer controls. Media bin along the bottom. Editor as a separate mode.

## Deployment modes

All rendering happens in the Vesper server; every UI is a remote front end. The same server code runs three ways (decided 2026-11-19):

- **Standalone:** one Vesper app with the server embedded in the binary, in the same process as the Oriel UI. Needs no IDN Node; the server's built-in Site Manager acts as a one-machine site.
- **Alongside:** the server and the UIs (Oriel, Cantor, Transept, …) as separate programs on one PC. Products exchange video and sound through IDN's same-machine shared-memory path instead of the network.
- **Distributed:** the server on its own box, the UIs and display boxes on other PCs, over the network.

## Media dependency policy

- On Linux, FFmpeg is a **system dependency** installed by `apt` (Ubuntu's build), loaded as shared libraries. We never vendor, bundle or statically link it, so Ubuntu, not this project, distributes the H.264/HEVC implementations. On Windows (decided 2026-11-23) the server ships a pinned **LGPL-only shared** FFmpeg build next to `vesper.exe`, linked dynamically and replaceable, with its licence and source notice (`docs/PACKAGING.md`).
- Hardware first: VA-API decode on the church boxes' iGPUs; for any future recording/streaming use VA-API encoders (`h264_vaapi`/`hevc_vaapi`), not x264/x265.
- Decoding may go through IDN's `idn-ffmpeg` adapter, which links the same system FFmpeg dynamically (decided 2026-11-19; this replaces the old rule that kept FFmpeg and the network video library strictly separate).
- Prefer royalty-free formats for anything we create: AV1/VP9 for recordings, MJPEG/JPEG for previews. Our network outputs (IDN, OMT) carry raw or their own codecs, not H.264.
- H.264/HEVC ("HX") camera streams from network sources go to the host's decoder; the network video library does not embed its own.

## Licensing

- The project license is **MIT/Apache-2.0**. No proprietary runtime or SDK is used, loaded, bundled or vendored.
- Network video is **IDN Open Protocol**, a separate MIT/Apache-2.0 library (`idn-open-protocol`) developed separately by the IDN maintainers and compiled in. It is used as a **git dependency** (`github.com/ADC-Industries/idn-open-protocol`, pinned to a release tag in every crate's `Cargo.toml`, recorded in `Cargo.lock`) and is never vendored or modified here. We only call it "compatible with NDI®" and carry the trademark notice: NDI® is a registered trademark of Vizrt NDI AB; neither this project nor the library is affiliated with or endorsed by Vizrt.
- Interoperability with ProPresenter comes from reading its file formats and public API, never from decompiling it or copying its code or assets.

## Milestones

1. ✅ **M0 – Data model + importer.** Workspace scaffold; `pro-import` reads a real ProPresenter backup and dumps our model as JSON. This proves the model covers real-world content.
2. ✅ **M1 – First pixels out** (OMT output added in batch 13 with `idn-omt`). Server renders a text slide on the GPU, headless, to one network video output. A CLI triggers slides. This proves wgpu headless + network video on Linux.
3. **M2 – Control app skeleton.** Discovery, library, playlist, slide grid, click to go live, live-state sync between two clients.
4. **M3 – Multi-screen.** Screens, looks, physical display outputs, video/image/audio media, transitions.
   - ✅ **M3a – Video and transitions.** `crates/media`: one player per video (decode-ahead thread, VA-API with per-stream software fallback, nearest-frame pacing, seamless loops); GPU YUV → RGB per stream; per-layer cut / dissolve in linear light; media transport. Soft loops, display outputs and the remaining transition styles are still to come.
   - ✅ **M3b – Audio.** `crates/audio` (mixer, engine thread, ALSA / null output, xrun counting) and audio decoding in `crates/media`; video soundtracks with the audio clock as the video clock (A/V within a frame across loops, seeks, pauses); the audio layer with audio bins and audio playlists (next / previous / shuffle / repeat); master, layer and per-output levels and mutes, meters; embedded audio on network outputs (planar float, matching timecodes, its own thread); Audio tab, meters and Settings ▸ Audio in the control app. Sound at playback rates other than 1 is still to come.
5. **M4 – Production features.** Network video input layer, stage display, timers, messages, props, announcements.
   - ✅ **M4.1 – Timers, messages, props, slide actions.** Timers run on the server (countdown, countdown to a time of day, elapsed; overrun / expiry; ticks once a second). Live data in rendered slides (`render::live`: data-link text with timer / clock formats, visibility conditions, colour triggers), re-rendered only when a shown value changes. Messages (token substitution, theme template or built-in banner; the last one shown is drawn), props (stacked, each with its own dissolve), slide actions run in order when a slide is triggered (skipped kinds counted). REST CRUD for timers, messages, props; props edited in the Edit view as one-slide documents; slide action edit ops. Stage layouts are recorded for M4.2.
   - ✅ **M4.2 – Stage display.** Stage screens render a stage layout with live data (current / next slide text following the playlist, notes, clock, timers, video countdown, slide pictures of the slide layer) and never the audience layers; the stage message (layout element or built-in top banner, optional flash); the layout per stage screen (`setStageLayout`, stored in the screen document; default: the first layout, else the built-in "Current / Next"); stage layout CRUD with built-in templates, edited in the Edit view like props (Data link insert). Oriel: Stage tab (screens, layout thumbnails, message box with presets), Screens ▸ Stage Screen ▸, Edit Layouts…. "Next" follows arrangements (the playlist item's, else the presentation's). Since 2026-12: a stage screen's layout is its **theme**, set per look (`Look.stageScreens`) like an audience screen's; `setStageLayout` and stage-layout slide actions switch it until the next look change (not stored); the live look is remembered across restarts. Oriel's Stage page is gone: stage themes are picked, made and edited from the Looks view's Theme row, the stage message is on the Show page's Stage tab. A screen document has no stage layout of its own any more (`ScreenKind::Stage` carries none): Import ▸ ProPresenter Library… turns each ProPresenter stage screen's assigned stage layout into every imported look's stage theme on the stage screen the user matches it to, the stage layouts going into the collection as stage themes.
   - ✅ **Network video: IDN Open Protocol only.** The official runtime and its loader were removed; IDN Open Protocol (compatible with NDI®) is the one network transport for outputs and the verification receiver. Schema 2 migrates stored `ndi` bindings to `idn`.
6. **M5 – Editor + packaging.** Slide/theme editor, server `.deb` (depends on ffmpeg libs, mesa VA-API drivers, avahi) + systemd units, control-app installers for Windows/macOS/Linux, Companion module.
   - **Packaging** (`docs/PACKAGING.md`): the server's `.deb` with its systemd unit for network-only boxes, the Windows server (cross-built, with its installer and a startup task), Oriel's `.deb`/AppImage and Windows installer; the owner's Windows test checklist. The display boxes' unit (`vesper-display.service`) came with the display outputs. Still to come: code signing, macOS.
7. **M6 – Church management connectors.** Vesper integrates with church management systems; it never becomes one. Connectors are read-only where possible and store no member data in Vesper.
   - **Planning Center Services:** import service plans (order of service) as playlists, with songs matched to the library, segment headers and arrangement/key hints.
   - **ChurchCRM:** service and event data, and announcements for signage.
   - **Rock RMS:** service plans and content channels, events and announcements, and check-in (parent pager).
   - **CCLI usage reporting:** Vesper logs every song shown live (CCLI number, title, date, and whether lyrics were projected, streamed or recorded), and produces the church's licence report: automatic submission through CCLI's reporting integration where available, plus a CSV/printable export for manual entry.
   - **SongSelect import (files and paste):** CCLI's SongSelect API partner program is retired, so Vesper imports what the church's subscriber downloads: lyrics `.txt`, ChordPro (Premium) and SongShow Plus `.usr` files, several at once (Import ▸ Song from SongSelect…), or SongSelect lyrics pasted as text (also recognised when pasted into Reflow). Sections become groups; title, writers, CCLI number, copyright and key become the song's metadata, so its copyright line shows under the words with the church's licence number; a song already in the library (same CCLI number) can be skipped, replaced in place or kept twice (`model::songselect`, `POST /api/v1/songselect/parse`). Settings ▸ CCLI holds the church's licence number (offering the one imported files carry), the copyright line on or off and its slides (`/api/v1/settings/ccli`). In the desktop app, an optional watcher (per computer, off by default) notices a SongSelect file landing in the Downloads folder, recognised by its content (`model::songselect::recognise`), and offers to import it through the same preview; it never imports by itself. No scraping or automated access to CCLI's sites.
   - **Report submission depends on CCLI's terms.** Automatic report submission needs CCLI partner access; until that's arranged, the fallback is the report export.
   - Shared features built on these: **parent pager** messages from child check-in (on the messages layer), **events/announcements feeds** for signage, **volunteer schedules** on stage screens.

## Product family roadmap

- **Signage** (formerly Vesper Narthex; owner, 2026-11-24): folded into Vesper and Mosaic, not a separate product. Authored in Oriel, rendered on a Vesper server as channels, shown on Mosaic displays (see `docs/PRODUCTS.md`). After M4.3 and M5.
- **Vesper Site Manager** (the site's administration; owner, 2026-12-27): an app of its own, taken out of Oriel. Oriel runs services; Site Manager looks after the machines, the people and the Codex.
- **Vesper Transept** (video switcher): product UI and workflow on IDN's `idn-switcher` engine (IDN roadmap R.15).
- **Vesper Cantor** (audio mixing console): product UI and workflow on IDN's `idn-mixer` engine (IDN roadmap R.16).
- **Vesper Codex** (library): hosts the content for Vesper/Oriel and signage (presentations, songs, media, themes) as **collections**, e.g. per campus, ministry or room (the sidebar shelves of presentations stay **libraries**, as in ProPresenter). It also stores the **settings backups** for Vesper, Oriel, Mosaic, Cantor, Transept and Herald. Codex is a **module of the Vesper server**; **every Vesper server keeps its own Codex** and a site may have several (owner, 2026-12-05): the site server's (the Site Manager box), and those of the boxes set to show their own (Vesper Site Manager ▸ Devices; a newly joined box shows the site server's). There is no main Codex: each Oriel picks the one its library works on; copies between Codexes are explicit (Send to, Open from). Other buildings reach the Codexes over the church VPN (routed, without NAT). A show box of the site server's Codex caches what it has scheduled and always plays from local disk, its edits are written through to that Codex, and a scheduled encrypted export protects it (documents and settings backups; the media folder needs its own backup). Machines move files over IDN's file channel between site machines. Plan: `docs/CODEX-PLAN.md`. Everything works on the LAN without the internet (internet outages are common); LAN outages are rare and are not a design priority, since the systems are remote-controlled anyway.
- No IDN Node or tools are bundled (owner, 2026-11-28; the few IDN programs that are, for media, the desk and Vesper Camera: `docs/PACKAGING.md`): since 0.2.0 no installer or package of Vesper's installs the IDN Node or `idn-cli` (the `vesper-idn-node` package and the Launcher's Windows `idn-node\` folder are retired; nothing drives or updates them, and no display box was set up with them, owner 2026-11-29). The server and Vesper Mosaic host the machine's Node (`vesper-idn-host`). Since IDN v0.4.0-Beta39 IDN ships no installers or UI, only components for carrying applications' installers; Vesper ships none of them (`docs/PACKAGING.md`). A Node Vesper hosts is carried by it (`host::Config::product` `vesper` or `vesper-mosaic-display`, the program's version, Vesper's release key); a release the Site Manager offers is logged and refused, since Vesper's own updater (the Launcher, Vesper Site Manager ▸ Devices) installs updates. No IDN module (health, Modbus, HTTP, SQL, the local MQTT endpoint, remote support; all off by default since 0.4) is used or turned on by Vesper.
- IDN's network checks come from its doctor library (the `idn-doctor` crate, `idn_open_protocol::doctor` before IDN Beta61; the GPU's from `idn_ffmpeg::doctor`), not the `idn doctor` program: the Vesper Launcher's diagnostics page and the server's `GET /api/v1/diagnostics/idn` (Oriel's Diagnostics dialog) run it in their own process and map its report with `protocol::idn_doctor` (groups problems first, IDN's explanation and fix per check; without a Node running on the machine, hosted or installed, its Node checks read "not used by this machine yet").
- **Vesper Herald** (intercom): product UI and workflow on IDN Voice (`idn-voice`).
- **Vesper Launcher:** installs, launches, updates and monitors the Vesper apps on each machine, and shows one of the site's pictures as a webcam for video calls (Vesper Camera, `crates/vesper-launcher/src/camera.rs`). One package or installer per platform, with its tray (`apps/launcher-tray`; Linux: `vesper-launcher`, the tray's desktop libraries only recommended).
- **IDN components Vesper adopts:**
  - `idn-ffmpeg` and `idn-audio` replace Vesper's own media decode and audio device I/O, so every product shares IDN's internal data transfer (system FFmpeg policy unchanged);
  - `idn-shq-gpu` for GPU SpeedHQ decode on Vesper's shared wgpu device;
  - `idn-omt` for OMT interoperability;
  - `idn-vcam` is used as is (Windows virtual camera);
  - IDN serves no pages of its own (since 0.4): Vesper's own management views show the Node and the Site Manager.
- **Platform direction:** IDN is built into the backends (the UIs are remote controls). Every Vesper server is always in a site, with exactly one Site Manager per site, a module of one Vesper server, with management and monitoring inside the software. A site's discovery server is always on IDN's standard port **5959** (nothing in Vesper moves it; machines, display boxes included, join a site by its server's host alone, and firewalls open that one port). A server on its own runs its own site; it can join another Vesper server's site as one of its machines (by code and/or approval), and its own Site Manager then stays off until it leaves. A server whose own site still has other machines can't join another (they'd be orphaned). Pairing at a server that isn't the site's server is relayed to the site's server: that server shows a pairing code the site's Site Manager made for it, and typed right the pairing is approved at once; otherwise an admin approves it there. Vesper products auto-join a default site (join approval to be designed). Who may administer the site is the site setting `access`: `open` (the default), `pin` (one admin PIN) or `users` (users with roles). With `open`, **any paired Oriel can approve new devices** into the site, remove machines and change the site's settings: pairing with the server is the only gate (see `crates/protocol/README.md`, "Site").
- **Taking a lost server's place** (owner, 2026-12-22): on a new PC, the Launcher's setup can restore from a Codex export (`.vcodex`) and its passphrase instead of starting a new site. The file is checked before anything is installed; after the install, the Launcher hands it to the new server (`POST /codex/export/imports/{id}/take-place`), which takes back the site, the collections and the lost server's settings and ID, and restarts it (`crates/vesper-launcher/src/restore.rs`, `Exports::take_place` in `vesper-codex`). Exports hold no media. The nightly exports go into the site's cloud backup with the machine's program settings (`settings-vesper`).
- **Vesper Mosaic** (displays): small boxes behind projectors, TVs and confidence monitors show chosen IDN sources full screen, configured centrally; video walls and multi-screen layouts. Covers Vesper's physical display outputs and the lobby (signage) screens. A Mosaic box runs Vesper's own program, **Vesper Mosaic** (`crates/vesper-mosaic-display`, owner 2026-11-28; it hosts the machine's IDN Node), not a Vesper server and not IDN's display service (no box with IDN's display service was ever deployed, and the server's client for it is gone: owner, 2026-11-29). The site's Vesper server manages the boxes (the `mosaic` module: found through their Launcher's report, screens, feeds, settings, the logo by the box's `PUT media/`, site-wide channels as IDN routers on the server's own Node) and Oriel is the UI (Screens ▸ Displays). It supports a single display and displays linked into a video wall (one box with several outputs, or several boxes, each screen a tile). Plan: `docs/MOSAIC-DISPLAY-PLAN.md`.
- IDN pieces folded into products: Cantor also covers `idn-dsp`, `idn-plugin-host`, `idn-daw` and `idn-asio`; IDN live captions (`idn-captions`) are integrated into Vesper and Transept; the IDN OBS plugin (`idn-obs`) is used as is; IDN Remote is not part of Vesper.

## Open questions

- Svelte vs Solid for the frontend.
