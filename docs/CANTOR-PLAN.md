# Vesper Cantor: plan

Vesper Cantor is the mixing desk of the Vesper family. Its engine is IDN's mixing desk
(`idn-mixer`, the `idn_mixer::Console` library) running **inside the Vesper server** while the
server's Cantor setting is on, as Vesper Transept's switcher does. Its app, `apps/cantor`, is a
remote control for that engine: its own Tauri desktop app in Oriel's style (shared packages),
its own installers and version (from 0.1.0), a product in the Launcher with its own per-app key.
The protocol is in `crates/protocol/README.md`, "Cantor".

## Decisions

- **Where it runs:** on any Vesper server with Cantor turned on in its settings (usually Vesper's
  own box).
- **Bus counts are the engine's:** 16 aux, 8 groups, 8 matrix, 8 FX, 16 DCAs, 8 mute groups,
  main L/R, a stream bus and the monitor (headphones) bus; paged on the console.
- **Shape:** 32 channels, 64 desk inputs, 48 kHz, blocks of 64 samples (1.33 ms; Config's
  Engine may pick 32, 128 or 256, taken with a restart of the desk).
- **EQ:** six bands (low shelf, parametric, high shelf) plus low cut and high cut in the UI (the
  engine has eight bands; two stay unused).
- **Noise suppression, de-esser, limiter:** the engine's built-ins, in the channel window's FX
  tab (inserts). No tape saturation or pitch.
- **Roles** use the site's existing access setups (nothing Cantor-specific): operators mix,
  recall snapshots, solo and talk; admin actions are routing, the desk's configuration, output
  endpoints and saving/deleting snapshots. In the `open` setup every PC acts as admin; in "open +
  PIN" admin actions need the admin unlock; with users, each user's own role.
- **Preamps:** 48 V and gain only when the stage box supports preamp control; otherwise trim
  (−20 to +40 dB).
- **Wedges:** Config lets an admin tick which aux buses are "Wedges"; Talk ▸ Wedges talks into
  those.
- **Vesper's sound** is a stereo pair named "Vesper", on channels 31–32 by default (movable): the
  server feeds its program audio into the desk in process.
- **"This PC"** is the engineer's PC: PFL/AFL headphones and the talkback mic travel over the
  network.
- **Transept:** when Cantor is on, Transept's stream faders drive Cantor's stream bus (the desk
  feeds the switcher's program sound); when off, Transept keeps its own stream mix.
- **Phones' talkback:** one desk channel. A "my mix" phone app comes later; the in-ear (IEM)
  flow itself is built server-side.
- **Snapshot fades:** the engine takes a fade per recall (0–10 s, default 0.2 s) but keeps none
  per snapshot, so Vesper keeps each snapshot's fade and passes it on recall.
- **Clock:** Auto / Sound card / Site clock / Own / a named IDN device.
- **FX** are included; the global FX rack and the per-channel FX tab come last (see below).

## Engine core in the server (done in this lane)

- The `cantor` setting (off by default): `PUT /api/v1/cantor {enabled}` (admins). The desk
  starts with the setting (and at every server start while it is on) and stops with it.
- Kept: the setting and the snapshots' fades in the machine's `cantor.json`; the desk itself in
  the engine's own files in the machine's `cantor/` folder. Both are one settings-backup item
  (kind `cantor`); a restore stops the desk, puts its files back and starts it again.
- `GET /api/v1/cantor`: Vesper's status and the desk's state. `PATCH /api/v1/cantor`: the
  engine's own commands (JSON merge patches) through a typed allow-list, with the role each
  needs. `GET /api/v1/cantor/plugins`, `…/plugin-params`.
- `cantorChanged` events from the engine's change notifications, coalesced (at most 10 a second).
- The meters socket `/api/v1/cantor/meters`: binary frames about 20 a second (channels' and
  buses' peak, RMS and gain reduction, loudness), with a channel's spectrum (RTA) on request.
- Capability `cantor`. The engine's plugin helper (`idn-plugin-host`) is the server's own
  program, `vesper --idn-helper idn-plugin-host` (IDN Beta72's helpers as calls).

## Transept on Cantor (done in lane C4)

- While the desk runs, Transept's stream (and the program's recordings) carry the desk's
  **stream bus**; when the desk stops they carry Transept's own stream mix again at once (a
  100 ms crossfade either way; no restart).
- The desk's output is tapped in the server (`src/cantor/stream.rs`): each bus Transept takes
  is found on two desk outputs by the output patch, or put on the two free outputs nearest the
  top. No IDN Node needed.
- Transept's Stream mix strip shows "Mixed in Cantor": a fader per desk channel on the desk
  (its send into the stream bus, `channel {n, stream: {level, on}}`), the stream bus's fader as
  the master (`bus {bus: "stream", fader, mute}`), operators as on the desk; no solos there
  (they're the desk's). Meters are the desk's channels and the stream as taken.
- The vertical version: following program, the stream bus; switched on its own, a desk bus an
  admin picks in Transept's Config ▸ Stream sound (default Matrix 1).
- The switcher's outputs with sound come onto free desk inputs by themselves with the machine's
  IDN Node (the engine's `switcher_inputs`).

## Monitor and talkback (done in lane C3)

- **Headphones to the engineer's PC:** `GET /api/v1/cantor/headphones` (WebSocket, operators)
  carries the desk's headphone bus (the solo, PFL or AFL by the desk's `solo_afl`, else the main
  mix) in Transept's monitor chunk format; the server taps the desk's output in process and cuts
  the two outputs the patch gives the headphone bus. PFL/AFL (`desk {solo_afl}`) is an operator's.
- **Talkback mic up from the PC:** `GET /api/v1/cantor/talkback` (WebSocket, operators, one PC at
  a time) takes 16-bit PCM at 48 kHz in the same chunk format and feeds it on desk input 62. The
  channel that plays it is the engine's talkback channel: a new desk names channel 30 (or the
  nearest free one below) "Talkback"; the admin picks another with `talkback_channel {n}`.
- **Talk destinations:** `talk {on, wedges, in_ears, devices, room, dim_db, iem_db, iem_dim_db}`
  (operators): the wedges are the aux buses an admin marks (`wedges {aux}`, kept in
  `cantor.json`), the in-ears the desk's own talkback into the in-ear mixes (every mix, or the
  mixes the phones in `devices` play now: `talkback {to_iem, iem_mixes}`, heard over the
  musician's mix at `iem_db`, the rest dimmed by `iem_dim_db`; IDN Beta66), the room the main bus with the PA dimmed while talking (no dim when the room isn't chosen).
  Hold-to-talk sends `talk` on press and release as text on the talkback socket itself (bug run
  1): in order with the microphone, so a quick tap's on and off never pass each other, and the
  socket gone (the PC off the network) the server turns talk off. `talk` through `PATCH` stays
  for admins' tools and tests.
- **The IEM flow** runs with the engine's defaults (UDP 29224, multicast, up to 32 phones); a new
  desk sets the phones' meters to 10 a second. The phones talk through IDN Voice (a talkback
  channel routed onto a desk input, listed under Routing ▸ Inputs ▸ Phones talk with who is
  talking); the engine's per-mix talkback inputs are gone since IDN Beta50, and so is the
  "Phones talk" channel a new desk used to get on the first of them (lane M1). The IEM mix
  commands go through Vesper (`iem_mix` operators, `iem_mix_add` / `iem_mix_delete` admins); the
  "my mix" phone app comes later. The desk's in-ear side for the phones' receivers (lane
  IEM-SERVE, wave 4) is the server's phones' port (`src/cantor/iem_port.rs`; protocol README,
  "Cantor ▸ Phones"): HTTPS 29215 for an `iem:` token alone (one per phone naming every mix it
  may use, `iem:a,b,c`), served through the hosted
  desk's own front (`idn_web::engine::handle_as`, `Console::events_as`), tokens and the port's
  certificate from the desk's own membership of the site (a member "Cantor" while Cantor is on).
- **Saving the desk:** since IDN v0.4.9-Beta48 dropping the engine's `Console` finishes a
  recording and saves the desk and the plugins' states. Vesper stops the desk by dropping it, both
  at the server's stop and when Cantor is turned off; it never runs IDN's process-wide shutdown
  hooks (`run_hooks` also sends every output's stop notices). Tests change a channel just before a
  stop (and just before turning Cantor off) and find it afterwards.
- **The app's side** (in `@vesper/client`, shared): `MonitorClient` (moved from Transept, which
  uses it too) plays the headphones; `TalkbackClient` opens the microphone (the browser's echo
  cancelling and noise suppression on), sends 10 ms chunks and, while held and connected, the
  app's talk body on the same socket (`talkError` from the server's answer).
  `apps/cantor/src/lib/pcAudio.svelte.ts` points both at Cantor for the Console's Phones and
  Talk panel (lane U1), and `cantorApi.ts` has `talkCommand`, `setWedges`, `setTalkbackChannel`
  and `setSoloAfl`.

## Headphones as IDN media (done in lane M1)

- **Why the desk's own IDN source:** IDN documents two ways a listener gets sound from the desk:
  the IEM flow (`idn-iem`: the channels marked IEM, each musician mixing them on a phone) and the
  desk's IDN source (`HOST (Cantor)`), whose channels are the output patch. The headphone bus
  (PFL/AFL, else the main mix) is a desk bus, not an IEM mix, and the patch already carries it on
  two outputs (Vesper patches it on a new desk), so the engineer's PC takes exactly those two
  channels of the desk's source: `InputConfig::audio_channels` (IDN's `channels/1`: the source
  sends no others), sound only. Nothing is started for a listener: the desk announces its source
  for as long as it runs (it is the desk's routable output anyway); a PC listening costs those two
  channels' sending (lossless float, about 3 Mbit/s), and on the server's own machine nothing but
  IDN's shared memory.
- **Server:** the headphones socket opened with `?format=idn` (capability `cantorIdnHeadphones`)
  sends no chunks but `CantorHeadphonesMessage` text: `idnSource {source, port?, channels,
  solo}` at once and again when the patch moves the bus, a solo comes or goes or the desk
  restarts; `unavailable {message}` while there is none (Cantor off, the desk starting, the patch
  carrying the bus nowhere). Open sockets are counted (`IdnListen`), pings and role checks as the
  chunks' socket (`api/cantor.rs`, `cantor/monitor.rs`).
- **App shell** (`apps/cantor/src-tauri/src/phones.rs`): the Launcher's IDN Node by
  `LauncherLink.nodeEndpoint`, else the machine's own (`Node::connect`), as Transept's previews; an
  IDN input (sound only, the two channels, `kind` sound card, the Node's encryption and link) and
  `idn_audio::Playback` on the Config page's device (ALSA on Linux, WASAPI on Windows; the shell
  lists the devices, `phones_outputs`), 10 ms buffer (idn-audio's low-latency monitoring mode),
  the device run at 48 kHz, each block pushed with its site time (`push_timed`: played by time
  where the PC follows the site clock). The volume is applied in the shell. Statuses go to the
  webview on a Tauri channel (`live` about once a second with the buffer, the device's delay and
  dropouts).
- **Fallback** (`apps/cantor/src/lib/phones.svelte.ts`, by itself, until the headphones are turned
  off and on again): the browser build or a server without the capability (from the start); no
  IDN Node; `unavailable`; the receiver failed (the device didn't open or was lost); no sound
  within 5 s; the source lost, or no sound, for 3 s; the socket closed. Then `MonitorClient` plays
  the socket's chunks as before (in the desktop app on the default output). A status under the
  phones' Config button says "IDN media" or "web audio", the reason in its tooltip and in the
  popover.
- **Not measured:** the end-to-end latency (no measuring runs on the shared lab machine). IDN's
  figures: the network well under 1 ms on a wired LAN, the 10 ms buffer, the device's own buffer
  (`outputMs` in the status) and the desk's block; the socket path holds 10 ms chunks plus the
  browser's scheduling.
- Talkback stays on its WebSocket.

## Cantor Live: recording and virtual soundcheck (lane Cantor Live 1)

The program is called **Cantor | Live** wherever users read it (window, app, menus, desktop
entry, the Launcher's tile, Oriel, releases); only the Windows shortcut files say "Cantor Live"
(a file name can't hold "|"). The family stays "Vesper Cantor", and "Cantor | Studio" is a
later program's name only. Identifiers that an installed update depends on stay
(`productName` "Vesper Cantor", package and program `vesper-cantor`, `org.vesper.cantor`, tags
`cantor-v*`, `/api/v1/cantor`, `PcApp` `cantor`).

IDN's desk records and plays back; Vesper drives it:
- **Record:** `record_start {channels?, name?}` / `record_stop` through `PATCH /api/v1/cantor`
  (operators); IDN's default format (32-bit float). Not while a soundcheck plays (`409`).
- **Where:** with the Codex hosted on this server, the desk's `ConsoleConfig::library` /
  `Console::use_library` is the Codex's library folder: a recording is one library item of kind
  `recording` (in `Recordings/`), never listed by Oriel's media browser (`MEDIA_KINDS`) and never
  shared between campuses (IDN's library keeps recordings local). Without it, the desk's own
  folder.
- **List, rename, delete:** `GET /api/v1/cantor/recordings` joins IDN's `recordings()`, the
  recording in progress and each folder's facts; rename sets the library item's title; delete
  is the library's (confirmed in the app; refused while recorded or played back). A recording in
  the desk's own folder can't be renamed or deleted from Vesper (IDN has no call for it).
- **Waveforms:** `GET /api/v1/cantor/peaks` from IDN's peaks, all tracks folded.
- **Virtual soundcheck:** `soundcheck`, `soundcheck_transport`, `soundcheck_live`,
  `soundcheck_loop` (0.5–1.5×, pitch kept); not while recording (`409`).
- **Load the desk from a recording:** `snapshot_from_recording` saves a new snapshot (never over
  one that exists); the app recalls it only on the operator's confirmation.
- Not in this lane: markers, the track player, the offline desk, exports, mix moves.

## Cantor Live: auto-mix, audio follows video, starters, feedback (lane Cantor Live 2)

All IDN's desk; Vesper offers and guards it (`crates/vesper-server/src/cantor/live.rs`):
- **Auto-mix (L3):** the desk switch (operators: `desk {automix}`, Tools ▸ Auto-mix) and per
  channel "in the auto-mix" and its weight (the channel window's Sends & Output); the strip's
  AUTO badge (lit while the desk's switch is on). Help: speech microphones, not music.
- **Audio follows video (L4):** a channel follows a camera of the Transept this server runs (the
  engine's `follows`, the camera's name); Vesper points `afv.switcher` at `HOST (Transept)` as a
  camera is given. No switcher here: the control is disabled and says so (`409` from the
  server). The strip's CAM badge.
- **Starters (L5):** IDN's "Spoken service" and "Worship band", offered on a new desk and from
  the Snapshot menu ("Start from…"), always after a confirmation that it replaces the layout.
  IDN keeps no snapshot first, so the server saves "Before <starter>" before applying one.
- **Feedback:** per bus `off | detect | notch` in the bus editor; a ringing bus's strip shows
  "Feedback 2.47 kHz" until IDN says `over`; in `notch` the notches (up to six) with "Clear
  notches". From `CantorStatus.feedback`, looked at every half second.

## Cantor Live: markers and the track player (lane Cantor Live 3)

All IDN's desk; Vesper offers and guards it (`crates/vesper-server/src/cantor/markers.rs`,
`tracks.rs`):
- **Markers (L7):** while recording, the Marker button in the header (or the M key) drops one
  at the moment it was pressed (`record_marker` with `ago_ms`, at most 10 s back), named and
  coloured after if wanted. Vesper drops markers itself while recording: when the slide layer
  shows another presentation or playlist item, "Song: / Scripture: / Presentation: <title>"
  (kind `song` / `scripture` / `presentation`), and "Section: <header>" (kind `section`) when
  the item sits under another playlist header (the playlist headers are how an operator marks a
  sermon or a section). `data` carries the presentation and playlist item IDs. The title is the
  church's own data and stays on the site. An admin setting (`auto_markers`, on by default)
  turns them off. Recordings: the markers on each waveform; in the soundcheck a Markers panel:
  go to one, previous/next, add at the playhead, rename, recolour, move, delete.
- **Track player (L8):** a track is a folder of WAV stems plus IDN's `track.json` (name, tempo,
  time signature, count-in `own|desk`, stems with roles, sections). IDN's media library has no
  kind for tracks, so they live in the desk's tracks folder, `machine/cantor/tracks/<track>/`
  (`ConsoleConfig::tracks`), outside settings backups. The Tracks page uploads a picked folder
  one stem at a time (`PUT /cantor/tracks/{t}/files/{f}`, RIFF/RF64 WAVE only, 2 GiB a file);
  a folder with its own `track.json` is described by it (converted in the browser), else the
  operator describes it (each stem's role guessed from its file name). Vesper keeps the set
  list (`set_list`); the player loads it (`player_load`). Transport, sections (jump at the bar
  line or at once), vamp, count-in (the track's own, else the desk's click), stop with a fade,
  next with no gap: IDN's `player_*`, operators. Where each stem role plays (`player_patch`)
  and a channel's `iem_only` (the in-ears hear it, never main, groups, aux, FX, stream, matrix
  or the recordings) are admins'; the page marks in-ear-only channels and warns when a click or
  guide would reach the room. The player and a soundcheck are one at a time (`409` both ways).
- **A slide starts a track:** the slide action `cantorTrack {track, countIn}` ("Start Track" in
  Oriel's Add Action menu): the player loads the set list from that track on (or the track
  alone when it isn't in the set) and counts it in (1 bar on the desk's click, or the track's
  own count-in). Only from an operator's trigger; a soundcheck makes it a no (said in the
  show's problems). Its track must exist when the slide is saved.
- **Control surfaces (L6):** Config ▸ Control surfaces (admins, `/cantor/surfaces`): a Mackie
  Control surface by MIDI port name (`idn_mixer::surface::Surface`) and OSC on a UDP port with
  an allow list of senders (`idn_mixer::osc::Osc`). Off by default, kept in Vesper's settings,
  started with the desk and dropped before it stops. IDN gives both full control on the LAN
  with no sign-in (OSC's only guard is the allow list), which the card says plainly. No mapping
  editor (the desk's own mapping). A Mackie surface that stops answering is opened again when
  the card reads the surfaces. Who is on the OSC port (IDN Beta69, `Console::osc_clients()`):
  the card lists the senders connected now (last heard, what each last sent, subscribed,
  meters, held back) and the refused ones with "Allow this address" (adds it to the allow
  list). It reads them on opening, when the status's `osc` counts change, and every 10 s while
  OSC listens.

## Lanes and waves

Wave 1
- **C1 Engine core** (above).
- **C2 App shell:** `apps/cantor` from Transept's shell on the shared packages: sign-in, per-app
  key through the Launcher, the Launcher product "Vesper Cantor", its build and release scripts;
  Console / Routing / Config tabs, header (snapshot menu, connection), footer status.

Wave 2
- **C3 Monitor and talkback:** PFL/AFL headphones to the engineer's PC (from the desk's monitor
  bus, as Transept's monitor socket does), the talkback mic from the PC into a desk input, Talk to
  Wedges / In-ears / Room, PA dim; the IEM flow on (phones later).
- **C4 Transept on Cantor:** the switcher's program sound from Cantor's stream bus while Cantor is
  on; Transept's stream strip drives the stream bus's levels; its own mix when Cantor is off; the
  switcher's outputs as desk inputs.
- **U1 Console:** layers (Inputs 1–16, 17–32, custom, DCAs), strips (meter, fader dB law, pan,
  mute, solo, badges, EQ thumbnail), the bus section (Aux / Groups / Effects / Matrix, paged),
  sends on faders, Main and Stream masters, mute groups, the phones fader with PFL/AFL, Talk
  buttons, the snapshot menu (recall, add, copy, update, delete).
  *Done:* `apps/cantor/src/lib/console/`. The desk's state is read defensively (`desk.ts`);
  changes go as the engine's commands through a queue that keeps a dragged control's latest value
  only and shows it until the desk has it (`queue.ts`); meters from the meters socket, drawn by
  one animation-frame loop straight in the DOM (`meters.ts`). Copy saves the desk as it is now
  under a new name, so it is offered only while the active snapshot is unchanged. Custom layers
  are read as `[{name, strips: [channel numbers, "dca:N"]}]` from Vesper's status (`layers`,
  for U3's Config to keep) or the desk's state. The rack above the strips came with U2.
  The Phones and Talk panel uses one interface for this computer's sound
  (`console/pcAudioPort.svelte.ts`): a stand-in until C3's headphones and talkback clients are
  wired behind it.

Wave 3
- **U2 Channel rack and channel window:** input (48 V, polarity, trim, delay, link), gate, EQ
  graph with draggable points and RTA, compressor graph with gain reduction, sends with tap
  points, outputs (Main / Stream / IEM), copy / paste / reset, previous / next; channel presets;
  recall safes on the console.
  *Done:* `apps/cantor/src/lib/console/` (`channel.ts` reads a channel in full and builds its
  commands; `Rack.svelte`, `ChannelWindow.svelte`, `EqGraph.svelte`). The rack above the faders:
  Input (48 V and the stage box's gain only where the desk reports a preamp for the channel,
  else trim −20 to +40 dB; polarity; low cut; the level before the fader), Gate and Dynamics
  (curve and threshold; the gain reduction), EQ (the graph with points for the low cut, bands
  1–6 and the high cut, and the channel's live spectrum: the meters socket's `{"rta": N}`),
  six send meters (estimated from the channel's meter where the send is taken, plus its level)
  and Main / Stream / IEM; "Full channel" opens the channel window. Its Channel tab: mono or
  stereo (the link) and the source (admins), gain or trim, delay; the gate's modes (gate,
  expander, ducker), key source and key filters; the six bands (LShv / PEQ / HShv) and the cuts,
  each value dragged up and down or reset by a double-click; the whole compressor. Sends &
  Output: a fader per aux send and the stream with its tap point (the engine's five) and pan
  (stereo auxes); Main / Stream / IEM, pan; group, DCA and mute group membership. FX: a frame
  for wave 4. The header: presets (load, save, delete: `preset_*`), copy settings and paste
  (`copy_channel`), reset (`channel_reset`, clicked twice), recall safe (admins), previous /
  next. Recall safes on the console (admins): "Recall safes" makes each strip's and bus's name
  switch its `safe`; safe ones are badged, and the snapshot menu says what a recall keeps.
  No server change: the allow-list already took these commands.
- **U3 Routing and minimum Config:** output endpoints (add, rename, remove), sources from IDN
  discovery, names and colours of channels, buses, DCAs, mute groups and groups, custom layers,
  the talkback mic channel, which auxes are wedges, snapshot recall scope and safes, identify,
  receiver kinds, the clock; output delay (up to 500 ms) and loudness per output.
  *Done:* `apps/cantor/src/lib/routing/` and `config/`. **Routing ▸ Inputs:** the channels
  (rows) against the desk inputs (columns, grouped by the device the sound starts at, then
  Local: this PC's talkback mic and Vesper L/R; Phones talk: IDN Voice channels with who is
  talking; Not routed: inputs a channel plays that nothing feeds); a click is `channel {n,
  source}`; the IEM column `channel {n, iem}`. **Routing ▸ Mixes:** the buses (rows) against the
  named output endpoints (columns, many to many): a bus put on an endpoint is patched onto free
  desk outputs of the endpoint's own (so its delay is its own; with none free, the outputs
  already carrying the bus are shared and the column says so), taken off by leaving the
  endpoint's outputs; each column shows who listens (name, kind, transport; Identify), its delay
  (0–500 ms on every output of it), its level (the meters' row of its first output's bus) and,
  carrying a metered bus (main, the stream bus, any bus with Loudness on: U7), that bus's short-term LUFS; add, rename, remove; the IEM flow panel
  beside. The server says where each bus sits in the output patch (`CantorState.busSources`), so
  the app never counts `bus:J` itself. **Config:** Inputs & outputs (the IDN sources from
  `GET /cantor/sources`, read from the engine's typed routing data, `Console::routing_view()`: the
  network's sources by their names as given and this machine's transmitters as `machine
  (name)`, the desk's own transmitter and endpoints left out; with Add: their channels routed
  onto the first free run of the desk's own receiver, `route {receiver: desk.receiver,
  changes: [{ch, tx, tx_ch}]}`, `ch` and `tx_ch` from 0, a free input being one below the
  receiver's channels with no route, runs no channel plays first; Take off: the same inputs
  with no `tx`, which clears them; without an IDN Node the engine's routing data is an error
  and the page says so; desk inputs in use with Identify; the named outputs with their listeners and
  Identify, add, rename, remove), Desk (names and colours of channels, aux, groups, matrix, FX,
  DCAs, mute groups, main and stream; custom layers kept by Vesper, `layers`), Monitoring & IEM
  (the talkback mic's channel, the wedges, this PC's headphones output where the browser can
  choose one), Snapshots (what a recall naming nothing takes and its default fade,
  `recall_defaults`; the recall safes), Engine (the clock, Auto / Sound card / Site clock / Own
  / a device feeding the desk; the block size, `PUT /cantor {block}`: Apply & restart audio).
  Admins change; operators see (Identify is theirs too). Loudness: IDN measures LUFS per bus
  strip (main and the stream bus always, another bus once its `loudness` is on: U7), none per
  output endpoint (not planned), so outputs show their level, and LUFS where they carry a
  metered bus.
  The desk routes only its own things (anything onto its own receiver; its own transmitter onto
  another receiver on this machine); Vesper sends `route` only onto the desk's receiver, and
  routes elsewhere are the IDN Node's and Site Manager's.
- **U5 Bus editing:** bus EQ and dynamics, the 31-band graphic EQ on main / aux / matrix /
  monitor, and what goes into each matrix mix.
  *Done:* `apps/cantor/src/lib/console/` (`bus.ts` reads a bus in full and builds its commands;
  `BusWindow.svelte`, `GeqPanel.svelte`, `MatrixContents.svelte`, `MatrixWindow.svelte`). A bus
  strip's EQ curve opens the bus editor: name and colour, the fader with its meter, Mute, Listen,
  an aux's pre / post fader and mono / stereo, recall safe (admins); previous / next step
  through every bus (main, stream, auxes, groups, FX returns, matrix mixes, the headphones).
  EQ & dynamics: the six bands as the channel's (no cuts: a bus has none, no RTA), the
  compressor with its curve, the limiter, and the bus's gain reduction (the meters' `bus_gr`
  section: 43 places, 0 main, 1–16 aux, 17–24 groups, 25–32 matrix, 33–40 FX, 41 stream, 42
  headphones; `bus_late` uses the same places). Graphic EQ (main, aux, matrix and headphone buses: the engine's `geq`): 31
  third-octave sliders, ±15 dB in 0.5 dB steps, the response drawn above; drag a band or sweep
  across several, double-click for 0 dB, "Flat" (clicked twice) and on / bypass. A matrix's
  Contents tab, and the Matrix tab's grid button (every matrix mix side by side): what goes into
  each (the engine's `sources`: main, aux 1–16, groups 1–8, FX 1–8), each on or off at a level;
  a desk holding fewer sources than a place gets the whole list. No server change: the
  allow-list already took `bus`, `matrix`, `group`, `fx` patches for operators (`safe` an
  admin's).

Wave 4
- **U4 FX:** the global FX rack (8 FX buses: the engine's reverb, delay including ping-pong and
  chorus, or a CLAP/VST3 plugin, or off; a new desk: vocal reverb, delay, chorus, short room
  reverb, the rest off) with each effect's parameters, return fader, mute, name and colour; FX
  returns on main by default. The channel window's FX tab: sends to the FX buses that aren't off
  (on, level, tap point), inserts (noise suppression, de-esser, limiter as switchable cards, then a
  plugin chain: add from the server's list, bypass, reorder, remove, parameters as sliders, "late"
  blocks shown as a warning); the strip's FX badge lights when any FX send is on.
  *Done:* `apps/cantor/src/lib/console/` (`fx.ts` reads the FX buses, a channel's FX sends and
  inserts and builds their commands, with tap tempo; `FxRack.svelte`, `PluginChain.svelte`,
  `ChannelFxTab.svelte`, `plugins.svelte.ts`). An FX return strip's EQ curve opens the bus
  editor on its Effect page (the FX rack): Off / Reverb / Delay / Chorus / Plugin (Plugin where
  the server lists any), each built-in's settings as the engine has them (reverb size, pre-delay,
  damping, width; delay time with tap tempo, feedback, tone, ping-pong; chorus rate and depth), a
  plugin chain on the FX bus (`insert` with `{"fx": K}`, the effect then `none`; Off takes the
  plugins away; the engine's order on an FX bus: the sends' sum, the built-in effect, the bus's
  EQ / compressor / limiter, the plugins, the fader; a plugin there must be set fully wet by
  hand, so a dry/wet or mix control gets a hint beside it, and a late plugin block passes the
  plain sends for that block), and where the return is heard: main unless kept out of it
  (`fx {fx, to_main: false}`, the Return panel's switch), and the matrix mixes taking it (after
  its fader, into main or not), and (U7) the aux buses its sends go into. Return level, mute, name and colour are the editor's strip. The
  channel window's FX tab: a send fader per FX bus that isn't off (on, level, tap point; one
  switched on at −∞ comes up at −10 dB), noise suppression (with its amount), de-esser
  (frequency, threshold, range, split band), limiter (ceiling, release), where the plugins sit
  (after the processing or before it), and the plugin chain (add from the server's list,
  bypass, drag or the arrows to reorder, remove, parameters as plain sliders; the meters'
  late blocks as a warning while the running count grows, cleared a few seconds after it stops
  (the counts never reset; non-zero alone isn't a warning); a pair's second channel shows its
  first's). Server: a new desk's
  FX buses named and set once (FX 1 "Vocal reverb", FX 4 a short "Room reverb"; the engine
  makes FX 1–3 a reverb, a delay and a chorus), and `plugin-params?fx=K` for an FX bus's plugin.
  FX returns into the auxes came with IDN Beta63: see U7.
- **U6 IDN's answers (2026-12-13):** the routing data's documented shape (the desk's receiver
  from `desk.receiver`, the `tx` forms, `ch` from 0, free inputs), the stream bus's LUFS on the
  endpoints carrying it, the meters' keys (`ch`, `out`, `late`, `bus_late`, `bus_gr`, `lufs`,
  `stream_lufs`, `auto`; no `channel_late`) and their 43 bus places, late warnings on growth
  (the server sends the counts modulo 3000, never clamped), the FX return's `to_main` switch,
  the fully-wet hint for plugins on an FX bus. The
  strip keys are confirmed: `{"fx": K}`, `{"group": N}`, `{"matrix": N}`, `{"bus": "main" |
  1–16 | "stream" | "headphones"}` for `insert`, `plugin_params`, `plugin_set`; a matrix mix's
  sources are 33 (main, 16 aux, 8 groups, 8 FX).

- **U7 IDN Beta63 (2026-12-14):** FX returns into the aux mixes, loudness per bus, the desk
  read through IDN's typed views. *Done:* the FX rack's **Sends to mixes**: one row per aux bus
  (the desk's name, Config's wedges marked "Wedge"), on and level, after the return's fader
  (`fx {fx, aux_sends: [null | {on, level}] × 16}`; switched on at −∞ it comes up at −10 dB);
  "Heard in" names those auxes. Operators, as the other FX settings. The matrix detour
  ("reverb in the wedges through a matrix mix") is gone from the rack and these docs. A
  snapshot carries `aux_sends` and `loudness` as the other bus settings (they are fields of the
  engine's bus; checked by the server test `cantor_fx`). **Loudness per bus:** the bus editor's
  Loudness switch on an aux, group, matrix mix or FX return (`loudness` on its command; off by
  default: a little CPU per metered bus); where it is on (and always for main and the stream
  bus) the editor shows momentary, short-term and integrated LUFS and "Reset integrated"
  (`loudness_reset`, which restarts every integrated reading on the desk, as the button says),
  and Routing's outputs carrying it show its short-term LUFS. The meters socket sends one
  `bus_lufs` section (43 places) in place of `lufs` and `stream_lufs`. **Typed views:** the
  server reads the meters (`Console::meters_view()`: the meters socket, Transept's strip
  meters) and the routing (`Console::routing_view()`: `GET /cantor/sources`) as typed values;
  the output patch places (`bus_pair`, `bus_sources`, the headphone bus, the FX returns) stay
  on `idn_mixer::desk`'s constants (the views carry no bus-to-`bus:J` map), and the state
  (`state()`, which has no typed view) stays JSON.

Then a review run, its fixes, one combined build and full test, and the release: Cantor 0.1.0
with a server patch release (and the Launcher and Transept where they changed).

## Questions for IDN's maintainers

Answered: the clock choice (auto / card / site / own / a named device), listeners per output
endpoint (names, kinds, transport), the recall fade (per recall), the block size (32, 64, 128 or
256), phone builds of the IEM receiver (the library supports them; the phone app is Vesper's),
per-channel meters for phones (`iem_meters`, in IDN 0.4.8), and (2026-12-13) the routing data's
shape, loudness (main and stream only), the meters' keys and places, the late counts, FX bus
plugin chains and `to_main` (see U6 above). IDN Beta63 (2026-12-14) added an FX return's
sends into the auxes, loudness per bus and typed routing and meters (U7). Not today: loudness
per output endpoint.
