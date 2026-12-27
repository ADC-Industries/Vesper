# Vesper Transept (livestream switcher app)

The control app of Transept, Vesper's livestream switcher. The switcher's engine (IDN's
`idn-switcher`) runs inside the Vesper server (`/api/v1/transept`, `crates/protocol/README.md`,
"Transept"; `docs/TRANSEPT-PLAN.md`); this app is a remote control for it, in Oriel's look: a
Svelte 5 + TypeScript web app on the public API, wrapped in a Tauri v2 shell for the desktop.
It has its own installers and its own version (0.1.0 to start), and the Vesper Launcher installs
and updates it as a product, as it does Oriel.

Names: `src/lib/config.ts` (`APP_FULL_NAME` "Vesper Transept", `APP_NAME` "Transept");
`src-tauri/tauri.conf.json` (`productName` "Vesper Transept", identifier `org.vesper.transept`,
program `vesper-transept`).

## What it does so far

- **Connect and sign in** as Oriel does, with the shared connect screen (`@vesper/ui`'s
  `ConnectScreen`): this PC's server, the linked ones, the ones on the network, an address;
  pairing with the server's code or a site admin's approval. A PC whose Vesper Launcher is in a
  site gets its Transept key from the Launcher (per-app keys, `@vesper/client`'s `LauncherKeys` for "transept", the shell's
  `launcher_app_key` commands); without one, Transept pairs by itself. Its servers and keys are its
  own (`localStorage` "transept.").
- **Roles** as in Oriel: operators switch, move cameras and go live; admins change the setup. A
  viewer (a site with user accounts and nobody signed in, or a viewer user) is told so and may
  sign in.
- **The shell** from the owner's design (TranseptMain): the Transept mark, Switcher / Library /
  Config, the program's format (from the server's Transept status; click: the format dialog), the
  server's name and the connection badge (click: disconnect). While a destination is live, an
  **ON AIR** chip with the stream's time (amber while one connects, reconnects or struggles;
  click: Config ▸ Streaming); while recording, **REC** with its time (PAUSED while paused; click:
  Config ▸ Recording); from the streams status (`src/lib/topbar.ts`, unit tested). The window's
  title is "Vesper Transept — <server>", with "· ON AIR" while live (`document.title` and, in the
  desktop app, the Tauri window's: capability `core:window:allow-set-title`). Transept off on the server: admins get **Turn on**
  (`PUT /api/v1/transept`), operators a message. A lost connection shows a Reconnecting banner.
- **Switcher** (the owner's TranseptMain, below, with the stream mix and Stream & record),
  **Library** (TranseptScenes, below) and **Config ▸ Output**, **▸ Recording**, **▸ Streaming**,
  **▸ Stream sound**, **▸ Cameras** (TranseptConfig, below) and **▸ Captions**, with rundowns on
  the Switcher and in the Library and captions under Program.

## The Switcher page

- **Preview and Program** as live video from the server's preview video socket
  (`/api/v1/transept/video`, protocol README "Transept" ▸ "Preview video"): H.264 decoded with
  WebCodecs (one `VideoDecoder` per stream, Annex B, no `description`) and drawn on a canvas at
  the next animation frame, newest picture only. A new `generation` or codec configures the
  decoder again; after joining, a discontinuity, a full decoder queue (more than 2) or a decoder
  error it waits for the next keyframe; it reconnects by itself. Where `VideoDecoder` is missing
  or can't decode the stream's codec, the same socket sends JPEG (≤ 15 a second) and a note
  says why (on Linux: install `gstreamer1.0-libav`). Each panel shows its scene's name and the
  camera's source, the engine's reason when a stream has no pictures, and FADED TO BLACK on
  Program while fade to black is on. The protocol logic is `src/lib/video.ts` (unit tested).
- **Rundown** (left, "Rundown" tab; it opens first while a rundown is active): the active rundown
  picked from the server's (`PUT /api/v1/transept/rundown`, protocol README "Transept" ▸
  "Rundowns"), its items (number, title, scene, planned length, the item's own transition) with
  the one on air (LIVE; HELD while program shows a scene picked by hand), the one gone to (NEXT:
  its scene is on preview, Take puts it on air), where the next step goes (UP NEXT) and those done
  (ticked); the on-air item's time since its scene went to program and what's left of its length
  (amber once over), and the notes of the items on air and next. A click on an item puts its
  scene on preview (never program); ▲ / ▼, Page Up / Page Down (anywhere on the page) and ↑ / ↓
  (in the list) step. The time is counted from the server's `onAirSince` on this PC's clock.
- **Scenes** (left, "Scenes" tab): every scene with its live thumbnail (its multiview tile, as
  in the Library; the page's video client subscribes to `inputs` for it; a scene the multiview
  leaves out shows the engine's drawing of it, as in the Library), its number (1–9), its
  camera and PGM / PVW; click puts it on preview, double-click on program. Each thumbnail has
  its **tally**: a red border while it is on program (on air), green on preview, from the
  engine's tally (`SwitcherStatus.tally`: shown there itself or as a layer of the scene there);
  a camera's own scene lights when its camera does. The Cameras panel's camera chips and the
  Library's input and scene thumbnails show the same.
- **Transition bar** under Preview: Cut, the T-bar (drag; let go from halfway on and the server
  finishes it, short of it it goes back), the length, the kind (Cut, Mix, Fade through black,
  Wipe with its direction, Luma with its pattern input, plain or inverted, in one list;
  `PUT /api/v1/transept/transition`), Take, and **Fade to black**,
  which needs a ~0.5 s hold (the button fills while held; a click does nothing) and shows when
  it is on.
- **Layers**: the global layers (over every scene) and the layers of the scenes on program and
  preview, top to bottom. Operators show and hide a global layer, or a layer of a scene made in
  the Library, with its eye (it fades over the layer's fade); a camera's own scene has none.
- **Cameras**: pick a camera; its status (online, unreachable, moving to a preset, its last
  error); the pan pad (held: moves at the speed set, let go: stops; the middle is Home), Wide /
  Tele and Focus − / + (held), Auto focus, and presets 1–9: a click recalls, Shift+click or a
  long press opens Store position / rename. The settings button opens Config ▸ Cameras with the
  camera picked.
- **Vertical** (right of Program, while the vertical version is made). Following program (the
  default): its 9:16 Program alone with "Follows program"; program's Cut and Take switch it.
  Switched on its own: its 9:16 Preview and Program as live video (`vertPreview` /
  `vertProgram`, on a video socket of its own), a picker for the scene on its preview, **Match
  main** (main's preview scene onto it), and its own **Cut** and **Take**. Space and Enter stay
  the main program's.
- **Stream mix** (the design's "Stream mix · Cantor"; `/api/v1/transept/sound…`, protocol
  README "Transept" ▸ "Stream mix"): a channel per source in the order Config ▸ Stream sound
  set (Vesper's show sound, cameras, network inputs, a sound card), each with its name, a dB
  scale (+5 … ∞, 0 dB at 80 % of the travel), a peak and an RMS meter behind the fader
  (`transeptSoundLevels`, green / yellow from −9 dBFS / red from −3), its level, **M**ute and
  **S**olo; the **STREAM** master on the right. A fader sends at most 10 changes a second and
  always the last; a solo shows the "… soloed · Clear" banner (solo is for monitoring: the
  stream doesn't change). The **headphones** button (off by default) plays the monitor on this
  PC through WebAudio (`/api/v1/transept/sound/monitor`: the soloed sources, else the stream
  mix; it says which, or "No sound"), behind an 80 ms jitter buffer, with a volume kept per PC
  (`src/lib/monitor.ts`, unit tested). The divider between the strip and the cameras panel
  sets the strip's width, kept per PC (double-click: the default; `src/lib/bottomLayout.ts`). "The room mix isn't affected", and
  "Open in Cantor" disabled until Cantor comes. A source that carries no sound (Transept off,
  its camera removed) has its name struck through and the reason as its tooltip. The logic is
  `src/lib/streamMix.ts` (unit tested).
- **Stream & record**: below.
- Operators and admins switch; a failure is a toast in the server's words.

### Stream & record

The right-hand column (the owner's TranseptMain), on `GET /api/v1/transept/streams` and
`…/streams/status`, kept current by `transeptStreamsChanged` (protocol README, "Transept" ▸
"Streams" and "Recording"; capability `transeptStreams`).

- **Destinations**: each with its state (Connecting…, LIVE, LIVE · struggling, Reconnecting,
  Failed), what it sends, dropped packets, reconnects and how long it has run, its backup
  ingest's state, and why it struggles (the server's error or problem). Before going live, a
  tick per destination says which ones Go live starts (each one's `selected` to begin with); a
  YouTube or Facebook destination without a key shows "No key".
- **Alerts** (problems that lasted 5 s): errors first, with what they're about and for how long.
- **Hold to go live**: held ~0.5 s, as Fade to black (it fills; a click does nothing). While live
  it becomes **End the stream…**, which asks first.
- **Record** / **Stop recording** (asks first) / **Pause** and resume; the recording's state with
  its time (REC 32:05, PAUSED 12:00), its file and ISO cameras, and the **disk**: free space and
  how long it lasts as the server works it out (`secondsLeft`: at the recording's real rate once
  it has run half a minute, else at what the settings take), with a warning under 10 minutes.
- The **encoder** (small) and a **clock** (the time here, and LIVE with the stream's time or Off air).
- Operators and admins use it; failures are toasts in the server's words.

### Captions

Under Program (protocol README, "Transept" ▸ "Captions"; `src/lib/CaptionsControl.svelte`, the
decisions in `src/lib/captions.ts`, unit tested):

- **On / off** (operators and admins; `PUT /api/v1/transept/captions/on`), where they go (CC, Picture,
  CC + picture), and the newest line (else the last one sent).
- **Type a line** (Enter sends; `POST …/captions/line`): the fallback when Vesper's live captions
  aren't running, or the only source when the setup says "typed". Space and Enter never cut or take
  while typing there.
- Not set up yet: the control says so, and admins get **Set up** (Config ▸ Captions).
- **Program's overlay**: while closed captions go out (mode `closed`), Program draws the lines over
  its video as a player shows CEA-608, and its heading says "CC on" (the band "in the picture" is
  already in Program's video, so it isn't drawn twice).

### Keys

| Key | |
|---|---|
| Space | Cut |
| Enter | Take |
| 1–9 | Scene 1–9 on preview |
| Page Down / Page Up | The active rundown's next / previous item to preview (a presentation clicker sends these) |
| ↓ / ↑ | The same, while the rundown's list has the focus |

Never while a text field or a select has the focus, a dialog is open or Ctrl, Alt or ⌘ is held;
a held key doesn't repeat a cut or a take. Fade to black has no key (it needs the hold).

## Library ▸ Rundowns

Transept keeps its own rundowns (not Oriel's playlists). In the Library page's Rundowns tab,
`RundownList` (the left column) lists them (date, items,
planned length; the switcher's active one marked) with **New** (a rundown for today);
`RundownEditor` edits the one picked: its name and date, its items in order (title, scene, length
typed as `m:ss`, the item's own transition and its length, notes for the operator), items added
from the scenes (titled as the scene), moved by dragging the handle or with the arrows, removed;
**Duplicate** and **Delete** (asked first). Changes stay in a draft until **Save** (one
`PUT /api/v1/transept/rundowns/{id}`, the items' IDs kept); the form's checks and the server's
`field` errors land on their field (`items[n].title` on that row); **Revert** drops them. Admins
edit; operators see the rundowns read-only.

## Unsaved changes

The forms with a draft (Library ▸ Rundowns' editor, the scene editor, Config ▸ Output, Recording
and Captions) register with `src/lib/unsaved.svelte.ts` while shown. Another page, Library tab,
rundown, scene or Config section, New / Duplicate, or disconnecting with changes unsaved asks
first (`UnsavedDialog`: **Save** saves, and stays if the save fails; **Discard**; **Cancel**).
Output's Save, when the change restarts the engine, asks that first and stays. Closing or
reloading the window asks the browser's own question.

## The Config page

From the owner's design (TranseptConfig): the sections on the left (Output, Recording,
Streaming, Stream sound, Cameras, Captions), the section's title with Transept at a glance
(format, engine, stream, recording, cameras ready) and the lock banner: while something streams
or records (the streams status's `busy`) what can't change and why, else the server's words when
it refused a format change with `409`.

### Output

- **Program size** (HD 720, HD 1080, QHD 1440, 4K, Vertical 1080, Square: the server's
  `TranseptResolution`) and
  **frame rate** (25, 29.97, 30, 50, 59.94, 60), saved with **Use this format**
  (`PUT /api/v1/transept/format`, admins). A change that restarts the running engine (it runs at
  another format) asks first: the engine restarts and program, the stream and the recording blink.
  Revert drops the pick.
- **Set vs running:** while the format set differs from the one the engine runs at
  (`format` / `runningFormat`), both are shown.
- **The GPU note** follows the status's `compositor`: on the graphics card, a warning for 4K and
  1440p above 30; on the processor (with the engine's reason), a warning above 720p30; unknown
  while the engine is stopped.
- **Also make a vertical version** (admins) turns the server's vertical version on or off at once
  (`PUT /api/v1/transept/vertical`; a `409` while live or recording is the lock banner). It is
  off and can't be ticked for a vertical or square program. Once on, its mode: **Follows
  program** (the default: program's scenes, the centre cropped) or **Switched on its own** (its
  own buses; the Library's vertical framing), saved at once. The preview shows a 9:16 frame beside
  the program's, the summary says "plus a vertical version", the GPU note weighs it above 30 fps
  and the top bar's chip reads "1080p30 · + vertical" while it is made. The logic is
  `src/lib/vertical.ts` (unit tested); the requests `src/lib/verticalActions.ts`.
- **Multiview** (a card below; capability `transeptThumbs`): the layout of the engine's
  multiview, the picture the live thumbnails are cut from: **Everything** (the default),
  **Scenes**, **Cameras** or **Preview and Program**, saved at once (`PUT
  /api/v1/transept/multiview`, admins; no restart, program untouched, not locked while live).
  Scenes it leaves out show the engine's drawing of them instead. The design has no place for it,
  so it sits under Output. `src/lib/ConfigMultiview.svelte`.
- **Operators** see it read-only.
- **The format dialog** (the top bar's format, the owner's TranseptFormat): the same controls,
  compact; the restart is asked in the dialog (the button becomes "Restart in …"); operators get
  it read-only with Close.
- The logic is `src/lib/format.ts` (unit tested); saving and the `409` lock are
  `src/lib/output.svelte.ts`.

### Streaming

- **The destinations**: name, service, where it sends (the platform's ingest, or the URL's
  server; never a path or key), the stream key (only "Set ••••1234" from `keyHint`, or that a
  platform has none and can't go live), quality with its bit rate at the program's format.
- **Add a destination** / **Edit** (admins; at most 16): the service (YouTube, Facebook, or
  Custom with an RTMP, RTMPS or SRT URL), name, **stream key** (write-only: a password field; a
  kept key shows as "Set ••••1234" with Replace… and Remove, and is never sent back to the app),
  a backup ingest (YouTube's own, or a URL), quality, adaptive bit rate and ticked for Go live.
  The form checks what it can; the server's `error.field` lands on its field.
- **Remove** asks first. A destination that's live can't be edited or removed (the banner says
  so; the server's `409` shows in the dialog if it races).
- Signing in to YouTube comes later (it needs a Google API project): the page says to paste the
  key from YouTube Studio.
- **Sends** (while the vertical version is on, or for a destination that sends it): Program or
  the vertical version (`mix`), for Shorts and Reels.
- **Operators** see it read-only.

### Recording

- **Format** (MP4 / MKV) and **quality** (its bit rate at the program's format); **what to
  record**: program always, each camera on its own (ISO), the vertical version beside it (while it
  is on), start when the stream goes live;
  **where**: the folder on the server (empty: the default, shown), the file names' start (an
  example below it), a new part every N minutes or MB, the free space kept; the disk's free space
  and how long it lasts. **Save** applies from the next recording (`PUT
  /api/v1/transept/recording/settings`, admins); **Revert** drops the changes.
- **Recordings**: the folder's files, newest first, with size, length and when written
  (`GET /api/v1/transept/recordings`; Refresh).
- **Operators** see it read-only.

The logic for both, and for the Switcher's panel, is `src/lib/streams.ts` (unit tested); the
requests and the status are `src/lib/streams.svelte.ts`.

### Captions

`src/lib/ConfigCaptions.svelte` (`PUT /api/v1/transept/captions`, admins; operators read it):
where captions go (Off, Closed captions, In the picture, Both), where the lines come from
(Vesper's live captions, which run on the server and are set up in Oriel, or typed only), the lines
shown in the picture (1–3) and the quiet seconds before they clear (Never, 3–60 s). A draft until
Save (Revert drops it); the server's `error.field` lands on its field.

### Stream sound

Which sources are in the stream mix (`PUT /api/v1/transept/sound/sources`, admins; operators
read it): Vesper's show sound, each camera, each network input, and a sound card (device from
`GET /api/v1/audio-input-devices`, and the channel pair), each with a switch. At most 8
sources and 7 cameras or inputs; a source switched off and on again keeps its level. Levels are
on the Switcher's strip. Not in the design's Config page (it has no sound section): a small
section of the same style.

### Cameras

- **The list**: every camera with its status dot, name, model, picture (its network source),
  control and status; click picks one. Below, the camera picked: its connection (model, picture,
  control, reply timeout, status and the last error) and its **presets** 1–16: names edited in
  place (`PUT …/presets/{n}`; empty: "Preset N"), and Store, which makes where the camera points
  now that preset.
- **Add camera** / **Edit** open the camera dialog (`POST` / `PUT /api/v1/transept/cameras`):
  name (1–64 characters, not taken), model (Generic, or PTZOptics: plain VISCA over TCP or UDP
  only), picture (a network source from `GET /api/v1/sources`, kept current by `sourcesChanged`;
  IDN and NDI®-compatible ones, not OMT; or a name or `host:port` typed; empty: none) and control:
  None, Network (needs a picture) or VISCA with its transport (VISCA over IP, Sony's framing, port
  52381; over TCP, 5678; over UDP, 1259), address (no port), port (follows the transport's
  default unless one was typed) and reply timeout (50–60000 ms, 1000 by default). The form checks
  what it can before saving; the server's `error.field` is shown on its field (and focused). The
  form's logic is `src/lib/cameraForm.ts` (unit tested).
- **Remove** asks first; the camera's scene goes with it.
- **Admins** change cameras; operators see the page read-only (they aim cameras and store
  presets from the Switcher).

## The Library page

From the owner's design (TranseptScenes), on the library API (protocol README, "Inputs, scenes
and layers"; capability `transeptLibrary`). Tabs on the left: **Rundowns** (below, "Library ▸
Rundowns"), **Inputs** and **Scenes**. Operators make and change scenes and titles (the
collection's documents), show and hide layers and change a title's text; admins also set up the
other inputs and the global layers; the others read. The server's errors are shown where they happen (a
`409` "in use" names what uses it).

- **Inputs**: every input with its live thumbnail and kind (a dot for its `problem`). The one
  picked shows its picture (its multiview tile, cut from the video socket's `inputs` stream;
  else a still's image, a colour, a title drawn here), its problem, the scenes and global
  layers that show it, **Edit** and **Remove** (asks first; the server's `409` names what uses
  it; a title's for operators, the others' for admins). A title has its **live text** (both
  lines, `PUT …/inputs/{id}/text`) for operators too. Operators get **Add title** (the dialog
  without the kind picker), admins **Add input**.
- **Add / edit an input**: its name and kind: a **network source** (picked from
  `GET /api/v1/sources` or typed), a **still** (an image from Vesper's media library: a bin,
  then its images), a **colour**, a **Vesper screen** (`GET /api/v1/screens`), a **title**
  (lower third, centre or top; text and second line; a font from `GET …/transept/fonts`; text
  and band colours; a preview) or a **camera preset** (camera and preset 1–16). The form checks
  first; the server's `field` lands on its field.
- **Scenes**: every scene in the switcher's order with a live thumbnail (its multiview tile, a
  camera's scene its camera's; else the engine's drawing of the scene, `GET
  /api/v1/transept/scenes/{id}/thumbnail`, asked for every 3 s while on screen and 0.6 s after
  its layers or the global layers settle, `src/lib/SceneStill.svelte` and `src/lib/sceneThumb.ts`;
  drawn from its layers until that arrives or without it; a thumbnail cuts off the tile's label
  strip, `LABEL_STRIP` of its height, when the tile is big enough), its number, PGM / PVW and its layer
  count, or **Input missing** (its `problem` as the tooltip) for a scene from the collection
  naming a camera or input this box doesn't have. The scenes made here and the titles are
  documents of the collection the server shows (protocol README, "Scenes and titles as
  documents"), so every box showing it has them. Operators and admins drag one to reorder (`PUT …/scene-order`; Alt+↑ / ↓ too) and make a new one.
  Under them the **global layers** with their eyes (operators), and Edit / Open for the global
  layers alone.
- **Scene editor**: the name (operators and admins), the layer count against 16 (the global layers counted),
  the safe area (5 %), **Send to preview** (operators; while the scene is on preview its real
  picture shows under the boxes), Duplicate and Delete (operators and admins; a camera's own scene is read-only,
  Duplicate makes an editable copy). The canvas is at the program's aspect; each layer a box
  (the global ones over the scene's): drag to move, the handles to resize; edges and centres
  snap to the frame, its middle and the safe area (Alt: no snap; Shift on a corner keeps the
  shape); arrow keys nudge (Shift: more), Delete removes. On the right the **layers** top to
  bottom (eye: show / hide live; up / down; Add layer: camera, input, scene or colour, scenes
  only where nesting stays within 4 and never a loop) and the picked layer's **properties**
  (name, source, position and size in percent, crop in percent from each side, opacity, fade,
  shown). **Save** sends the scene whole (`PUT …/scenes/{id}`, the server's visibility kept)
  and each global layer changed; **Revert** drops the changes. A server error with a field
  (`layers[2].rect`) lands on that layer's field and picks it. The decisions (geometry, limits,
  bodies, field errors, input forms, tiles) are `src/lib/library.ts` (unit tested).
- **Main / Vertical framing** (over the editor, while the vertical version is on): Vertical
  shows the scene in the 9:16 frame, each layer where the vertical version shows it (dashed: the
  centre crop, solid: placed by hand). Drag a box to move it, its handles to resize; the picked
  layer's **Pan** across its picture and **Width** shown set its crop; **Back to the centre**
  per layer, **All to the centre**, Revert and **Save** (`PUT …/scenes/{id}/vertical`, operators and admins;
  a camera's own scene too). Global layers are placed by the server. While the vertical version
  follows program a note says the framing isn't used until it is switched on its own. The centre crop's
  arithmetic is the server's, in `src/lib/vertical.ts` (unit tested).

## Layout

```
src/
  main.ts, App.svelte          entry; connect screen or main view
  lib/config.ts                product name, storage prefix, client name
  lib/creds.ts                 Transept's store of servers, keys and preferences ("transept.")
  lib/session.svelte.ts        link, connection, who this window is, Transept's status, the page
  lib/logic.ts                 the shell's decisions, pure (unit tested)
  lib/MainView.svelte          top bar over the page, or over Transept off / not allowed
  lib/TopBar.svelte            the top bar (ON AIR / REC chips, the window's title)
  lib/topbar.ts                the chips' and title's wording, pure (unit tested)
  lib/unsaved.svelte.ts        unsaved changes: the forms' guards and the question (UnsavedDialog.svelte; unit tested)
  lib/SwitcherPage.svelte      the Switcher page (layout, keys, the video client's life)
  lib/VideoPanel.svelte        Preview / Program: live picture, scene name, stream errors
  lib/TransitionBar.svelte     Cut, T-bar, length, fade to black (hold), kind, Take
  lib/LeftColumn.svelte        Rundown / Scenes and Layers
  lib/RundownPanel.svelte      the Switcher's Rundown tab: picker, items, on air / next, timing
  lib/RundownList.svelte       Library ▸ Rundowns: the rundowns, New
  lib/RundownEditor.svelte     Library ▸ Rundowns: the rundown picked (rundownPick.svelte.ts), its items, Save
  lib/rundown.ts               rundowns' decisions, pure (roles, timing, keys, lengths, the draft; unit tested)
  lib/rundownActions.ts        the rundowns' requests (steps as toasts; the editor's throw)
  lib/CamerasPanel.svelte      camera picker, status, pan pad, zoom, focus, presets
  lib/StreamMix.svelte         the stream mix strip: faders, meters, mute, solo, the master
  lib/streamMix.ts             the strip's and Stream sound's decisions, pure (unit tested)
  lib/sound.svelte.ts          the stream mix's requests and its meters
  lib/monitor.ts               the headphones monitor's chunks and scheduling, pure (unit tested)
  lib/monitorClient.svelte.ts  the monitor socket played through WebAudio
  lib/bottomLayout.ts          the Switcher's bottom row: the strip's width, pure (unit tested)
  lib/ConfigSound.svelte       Config ▸ Stream sound: the sources in the mix
  lib/video.ts                 the video socket's protocol, pure (unit tested)
  lib/videoClient.svelte.ts    the video socket and WebCodecs / JPEG decoding in the browser
  lib/switcher.ts              the page's decisions, pure (keys, hold, T-bar; unit tested)
  lib/actions.ts               the switcher's and cameras' requests (errors as toasts)
  lib/toasts.svelte.ts         toasts, and Toasts.svelte to show them
  lib/ConfigPage.svelte        the Config page: sections, at a glance, the lock banner
  lib/ConfigOutput.svelte      Config ▸ Output: size, frame rate, the restart confirmation
  lib/FormatControls.svelte    the format's controls (Config ▸ Output and the format dialog)
  lib/FormatDialog.svelte      the top bar's format dialog
  lib/format.ts                the format's choices, restart, GPU note, lock text, pure (unit tested)
  lib/output.svelte.ts         saving the format; a 409's message for the lock banner
  lib/ConfigCameras.svelte     Config ▸ Cameras: the list, connection and presets, Remove
  lib/CameraDialog.svelte      add / edit a camera
  lib/cameraForm.ts            the camera form's defaults, checks and request, pure (unit tested)
  lib/LibraryPage.svelte       the Library page: tabs, inputs and scenes lists, global layers, video for thumbnails
  lib/InputView.svelte         an input: picture, uses, live title text, Edit / Remove
  lib/InputDialog.svelte       add / edit an input (every kind)
  lib/SceneEditor.svelte       the scene editor: canvas, layers panel, save
  lib/LayerProps.svelte        the picked layer's properties
  lib/Thumb.svelte             a live thumbnail cut from the multiview (SceneStill: the engine's drawing of a scene; SceneMini: a scene drawn from its layers)
  lib/library.ts               the Library's decisions, pure (unit tested)
  lib/libraryActions.ts        the Library's requests
  lib/VerticalPair.svelte      the Switcher's vertical Preview / Program, Cut and Take
  lib/VerticalFraming.svelte   a scene's vertical framing (Library ▸ Scenes, Vertical)
  lib/vertical.ts              the vertical version's decisions and centre crop, pure (unit tested)
  lib/verticalActions.ts       the vertical version's requests
  lib/StreamPanel.svelte       the Switcher's Stream & record panel
  lib/HoldButton.svelte        a button that acts when held (Go live)
  lib/ConfigStreaming.svelte   Config ▸ Streaming: the destinations, Remove
  lib/DestinationDialog.svelte add / edit a destination (the write-only stream key)
  lib/ConfigRecording.svelte   Config ▸ Recording: the settings, the disk, the recordings
  lib/streams.ts               streams' and recording's wording, disk time, key field, forms, pure (unit tested)
  lib/streams.svelte.ts        the streams' settings, status (transeptStreamsChanged) and requests
src-tauri/                     the desktop shell: mDNS discovery, the Launcher's key, single instance
scripts/shots.mjs              screenshots against Oriel's stub server (test/stub/transept.mjs, rundowns.mjs)
```

## Developing

```sh
npm ci                         # once, at the repository's root (npm workspaces)
cd apps/transept
npm run dev                    # http://localhost:5174, /api proxied to VESPER_SERVER (default 127.0.0.1:5555)
npm run check && npx vitest run && npm run build
npm run shots                  # PNGs in <tmp>/transept-shots (both 1920×1080 and 1366×768;
                               # SHOTS_PICTURES=failed keeps only failed steps' pictures)
```

## Desktop app

Built like Oriel's (WebKitGTK development packages on Linux; see `apps/oriel/README.md`):

```sh
packaging/transept/build.sh linux      # .deb + .AppImage
packaging/transept/build.sh windows    # NSIS installer, cross-built
```

The Linux `.deb` depends on GStreamer's base, good and libav plugins (the switcher's video is
H.264, which WebKitGTK decodes with them) and recommends the bad plugins. Releases:
`scripts/release.sh transept <version>` (tag `transept-v<version>`; `docs/PACKAGING.md`).
