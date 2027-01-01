# Vesper Transept plan

Vesper Transept is the livestream switcher of the Vesper family. Owner decisions:

- The switcher engine runs **inside the Vesper server**, turned on by the box's Transept
  setting (`PUT /api/v1/transept`). It isn't a separate service.
- The engine is IDN's `idn-switcher` (the `idn_switcher` library), used through its public API
  only. Library problems go to the IDN maintainers as black-box reports and are never patched or
  worked around here.
- The UI is its own product, `apps/transept`, which the owner is designing. The server lanes
  expose what it needs.

## Done: cameras (lane 1)

- PTZ cameras kept on the box (`machine/transept.json`): name, model (`generic`, `ptzOptics`),
  network source, control (network, or VISCA over IP / TCP / UDP with address, port and reply
  timeout), and names for presets 1–16.
- Moves (the pan pad with speed, Wide/Tele, auto focus, manual focus near/far/stop with speed,
  stop, home), preset recall, store and rename over REST; camera status in `transeptChanged`.
  Operators move cameras and admins set them up. See the protocol README, "Transept".
- Camera status from the engine's VISCA replies (IDN v0.4.7-Beta46): `online`/`unreachable`
  from whether the camera answers (over UDP too, within its `replyTimeoutMs`), the last reply
  (`ack`, `done`, `error` with VISCA's code), and a recalled preset's `movingTo` cleared when the
  camera says `done` (5 s remain as a backstop for network cameras).
- The engine starts and stops with the setting and restarts on request. It starts with its
  program unannounced (`SwitcherConfig::publish_program = false`), so turning Transept on
  without cameras doesn't add a black `HOST (Transept)` source; lane 2 announces it once there
  is a scene.
- **Not in the engine:** PTZOptics' HTTP-CGI control isn't in IDN and isn't planned. Image
  settings (exposure, white balance) aren't part of the engine's camera control.

## Done: switcher core (lane 2)

- **Scenes:** one per camera for now (`TranseptScene`, kept with a stable ID, named as the
  camera, removed with it), an engine scene input (`Source::Scene`) with one full-frame layer
  of the camera's input. The stored type has `layers` (a layer's `source`) so lane 3 adds
  placement, titles and global layers to it without a migration.
- **Buses over REST** (operators): preview, program, cut, take (the engine's `auto`), the
  T-bar with release (from halfway on it completes, short of it it goes back), fade to black
  (toggle or set), the transition (cut, mix, fade through black, wipes left, right, up, down
  and circle; length and soft edge). The scenes last on program and preview are kept and put
  back at the engine's next start. `transeptChanged` carries `switcher` (buses, transition,
  `inTransition`, `position`, fade to black), read by the watcher on the engine's
  `wait_change` (at most every 250 ms without a change, at most 25 reads a second).
- **The program announced** (`Switcher::publish_program(true)`) while there is a scene, out of
  the source lists while there is none. The preview and multiview outputs aren't on the
  network (the UI gets their pictures in process).
- **Program format** as a setting (admins): 1280 × 720, 1920 × 1080, 2560 × 1440 or
  3840 × 2160 at 25, 29.97, 30, 50, 59.94 or 60 fps, applied by restarting the engine; default
  1920 × 1080 at 30 with the GPU, 1280 × 720 at 30 on the CPU. (To be refused while
  streaming or recording once lane 4 adds them.)
- **GPU:** the engine composites on the renderer's wgpu device (`SwitcherConfig::gpu_device`,
  `render::process_device`), only when it is a hardware GPU; the renderer's device now asks
  for the adapter's storage-buffer limits, `SHADER_F64` and (integrated GPUs)
  `MAPPABLE_PRIMARY_BUFFERS` where offered. The status's `compositor` is the engine's word.
- **The machine's IDN Node** is handed to the engine (`node`, and `secure` from its
  `secure_config`) when the server has one.
- **Frames in process** for the UI's video (lane SV): `Transept::tap(Feed::Program | Scene(id)
  | Camera(id), f)` (the program's `program_output().tap`; a scene or camera through
  `tap_input`, every program frame at full size), `Transept::multiview_jpeg()` (960 × 540) and
  `Transept::generation()` (taps end with their engine).
- **Not done here:** `Source::Ptz {camera, preset}` inputs, luma wipes and the multiview's
  layout came with lane 3 (below); stingers are still to come.

## Done: inputs, scenes, layers and titles (lane 3, server side)

Server only (`crates/vesper-switcher/src/transept/library.rs`, `src/api/library.rs`,
capability `transeptLibrary`); the protocol README's "Inputs, scenes and layers" has the API.
The Library UI (lane U3) is done: `apps/transept` README, "The Library page".

- **Inputs** besides cameras, kept in `machine/transept.json` with the rest: network sources,
  **stills** from Vesper's media library (read once, fitted within the program, handed over as
  pictures: `Source::Still`), colours, **Vesper's own screens** (`Source::Feed`: a thread per
  screen input hands the engine the screen's newest rendered picture when it changes, at most at
  the program's rate, converted to Y′CbCr 4:2:2 with its alpha; no network hop), **titles**
  (`Source::Title`, `set_title`: a text, a second line and a style, `lowerThird`, `centre` or
  `top`, with font, colour and band; operators change the text live) and **camera presets**
  (`Source::Ptz`: the engine moves the camera to the preset when its scene goes to preview).
  Admins add, change and remove them; one in use (a layer, a global layer, the luma wipe, a
  preset of a camera) isn't removed (`409` naming the users).
- **Scenes made here:** created, renamed, changed whole, removed, reordered, and duplicated (a
  camera's automatic scene too, which stays as it was and isn't edited). Up to 16 layers each
  (the global layers counted): a camera, an input, another scene (nested at most 4 deep, never
  itself) or a colour, placed and sized, cropped, with opacity, visibility and a fade. Layers are
  numbered by Vesper and the engine keeps the numbers, so operators show and hide a layer
  (`scene_layer_visible`, fading) by the same number across restarts; the visibility is kept.
- **Global layers** (`set_global_layer`, at most 8): over every scene (a logo, a lower third),
  sent as a copy on top of each scene's layers; operators show and hide them everywhere at once
  (`global_layer_visible`).
- **Luma wipes:** transition kind `luma` with a `pattern` input (a greyscale still) and
  `invert`.
- **Multiview layout:** the status's `multiview` lists the engine's tiles (`multiview_layout`)
  with what each shows (program, preview, a camera, an input or a scene by Vesper's ID) and its
  rectangle, so the app crops the `inputs` video stream into live thumbnails.
- **Restored** at every engine start: cameras, then inputs, then every scene as an empty scene
  input, then the global layers' definitions, then each scene's layers and the transition.
- **Not done (later):** stingers (the engine's stingers play a clip input, and the library's
  `Source` has no file input: needs a file/media input first); the rest of the engine's layer
  look (rotation, blend modes, borders, rounded corners) and filters (chroma/luma keys, LUTs);
  title fields, clocks, timers and data-driven titles; a lower third fed from Vesper's current
  slide text (a screen input showing a lower-third look does that today). (Scenes and titles as
  Vesper documents: done, lane T3 below; scene thumbnails from `scene_jpeg` and a chosen
  multiview layout: done, lane T7 below.)

## Done: scenes and titles as Vesper documents (lane T3)

Server side (`crates/vesper-switcher/src/transept/documents.rs`; the protocol README's "Scenes and
titles as documents"). Designed as the nearest collection document kinds (macros and clear
groups: `showdocs`, `CollectionUpdate`, the Codex writer).

- **Two collection document kinds**, `transeptScene` (`TranseptSceneDoc`: name, sort key,
  layers, vertical framing) and `transeptTitle` (`TranseptTitleDoc`: name, sort key, the
  `TranseptTitle`), in `data::COLLECTION_KINDS`: loaded with the collection, written by the
  Codex writer (change log, trash, `documentChanged`), in packages and exports (Open from can
  pick a scene, with the titles and scenes it shows), show boxes' mirrors and write-through. Generic routes
  `/api/v1/transept-scenes` and `/api/v1/transept-titles`, checked as documents only.
- **Roles (owner, 2026-12-07):** operators make, change, reorder, duplicate and delete scenes
  and titles (the documents routes, Transept's own scene routes, a scene's vertical framing, a
  title input); viewers read them. The other inputs, the global layers and the rest of the
  setup stay admins'. Transept's Library gives operators the scene editor and **Add title**.
  Open question for the owner: a camera's own scene's vertical framing is operators' too for
  now (the route doesn't tell the scenes apart); say if it should stay admins'.
- **Stay the box's** (`machine/transept.json`, its settings backups): the setting, format,
  cameras and their own scenes, the other inputs (network sources, stills, colours, screens,
  presets: per-box hardware and media), global layers, rundowns, captions, the vertical
  version's setup, the stream mix, the buses; and the **show-time state**: layers shown or
  hidden by operators and a title's live text where they differ from the documents (an
  operator's change is never a Codex write: it must work while a show box's Codex is away),
  and the order of the scenes (new ones from the collection go last, by sort key).
- **One view:** the library keeps working on one document; scenes and titles come from the
  collection (`compose`), the file keeps the rest (`machine_part`). A change through
  Transept's routes is checked against the box, written into the collection (forwarded to the
  Codex from a show box; `503`, nothing kept, while it can't be reached), then the file.
  Any change of the documents (an edit here or on another box, a sync, a package, a switch of
  collection) is taken at once (`Shared::set_data` → `Transept::take_documents`): titles set
  again, scenes added, renamed or removed and every scene's layers sent again.
- **Moved, not kept twice:** a settings file from before (an older server, an old settings
  backup restored) has its scenes and titles written into the collection at the next start or
  restore and dropped from the file (a document already there wins). While the collection
  can't take them (a show box whose Codex is away) they stay in the file and the library works
  from it as before, until the next start.
- **Decision: a scene naming a machine-local input on another box** (a camera, an input or a
  scene that box doesn't have) is **kept**, shown as **"input missing"**: the layer shows
  nothing (transparent on the engine, never black), the scene's `problem` names the layers, and it
  works as soon as a camera or input of that name exists there: a scene document carries the
  names of the cameras and inputs it shows (`names`, by ID), and a box without that ID shows
  its own of the same name (ignoring case; found again when one is added or renamed, and then
  saved with this box's ID, the name kept, so every box keeps finding it). It stays editable there, its missing
  layers kept as they are. (A title is a document, so a scene showing a title finds it on
  every box of the collection.)
- **Settings backups** no longer hold the scenes and titles: the collection does (its export,
  a sync, the trash and history of the Codex).
- **Not done:** Oriel's Open from dialog doesn't list Transept scenes yet (the API does);
  the Transept app has no Send to / Open from of its own; a title's history (only presentations,
  playlists, themes and macros keep versions).

## Done: the Switcher page (lane U2)

`apps/transept`'s Switcher page from the owner's design (TranseptMain); details and keys in
`apps/transept/README.md`, "The Switcher page".

- **Live Preview and Program** from the preview video socket: WebCodecs H.264 to a canvas, or
  JPEG on the same socket where `VideoDecoder` or the codec is missing, with a note naming
  `gstreamer1.0-libav` on Linux. The protocol logic (header, keyframe waits, generations,
  discontinuities, the decoder's queue) is `src/lib/video.ts`, unit tested.
- **Scenes** (click: preview, double-click: program, keys 1–9), the **transition bar** (Cut on
  Space, Take on Enter, never while typing; the T-bar with the server's release; kind and
  length; Fade to black on a ~0.5 s hold), **Layers** (what program and preview hold),
  **Cameras** (status, held pan pad / zoom / focus with speed, Home, Auto focus, presets 1–9
  with store and rename behind Shift+click or a long press).
- **Placeholders** for the rundown (since done, lane S6); Stream & record came with lane U4 and
  the stream mix strip with lane S7 (below).
- **Not yet:** live scene thumbnails (the multiview's layout isn't exposed: the inputs stream
  is subscribed once it is); the video socket can't carry a site user's session header (a

- **Placeholders** for the rundown (since done, lane S6) and the stream mix (later milestones);
  Stream & record came with lane U4 (below). Live scene thumbnails came with lane P1 (the
  `inputs` stream cropped by `multiview`, label strips cut off).
- **Not yet:** the video socket can't carry a site user's session header (a
  browser WebSocket has no headers), so on a site with access `users` the video needs the
  PC's own key to be an operator's.
- The protocol's transition kind is `TranseptTransitionKind` in TypeScript: it and the show
  model's `TransitionKind` were both written to `TransitionKind.ts`.

## Done: Config ▸ Cameras (lane CC)

`apps/transept`'s Config page from the owner's design (TranseptConfig), with its first section;
details in `apps/transept/README.md`, "The Config page".

- **Shell:** the sections (Output, Recording, Streaming: "comes later"; Cameras), Transept at a
  glance, and the slot for the "locked while live" banner (filled once lane 4 adds streams and
  recordings).
- **Cameras:** the list (status, name, model, picture, control), Add / Edit (name, model, picture
  from the server's network sources or typed, control none / network / VISCA over IP, TCP or UDP
  with address, port defaulting per transport and reply timeout), Remove with a confirmation,
  preset names 1–16 and Store. Field errors from the server land on their field. Admins edit,
  operators read. The Switcher's camera settings button opens it with that camera.
- **No server change:** the cameras REST and `GET /api/v1/sources` had what it needs.
- **Not in the design's page yet:** the design's "starting speed" and "swap left/right, up/down"
  per camera aren't camera settings in the server; the design's Test button neither (the status
  shows whether the camera answers).

## Done: Config ▸ Output and the format dialog (lane CO)

Frontend only (`apps/transept`); details in `apps/transept/README.md`, "Output".

- **Config ▸ Output:** program size (720p, 1080p, 1440p, 4K) and frame rate (25–60), saved with
  `PUT /api/v1/transept/format` (admins; operators read-only); a change that restarts the running
  engine asks first; the format set and the running one are both shown while they differ; the
  design's GPU note from the status's `compositor`. "Also make a vertical version" came with
  the vertical version (lane S8b, below).
- **Format dialog:** the top bar's format chip opens the owner's TranseptFormat dialog (the same
  controls, compact); operators see it read-only.
- **Lock:** a `409` from the format route shows the server's message in the Config page's lock
  banner (and in the dialog). Since lane U4 the controls are disabled ahead of it while the
  streams status says `busy`.

## Done: settings backups and the video's stop notice (lane BN)

- **Backups:** `machine/transept.json` (the setting, format, cameras and presets, the cameras'
  scenes, the buses, the transition; since lane T3 not the scenes made here nor the titles,
  which are collection documents) is an item of the box's settings snapshot (key
  `machine/transept.json`, kind `transept`; `vesper-codex`'s `backups/vesper.rs`). A restore
  that writes or removes it has the server take it at once (`codex::Server::reload_transept` →
  `Transept::reload_restored`): the engine stopped, the file read again, the engine started
  when the restored setting is on. The watcher never keeps the buses over a file it didn't
  write (the restore's). A full restore of a snapshot without the item removes the file, as
  for any item: Transept off, no cameras.
- **Secrets never in backups:** `TRANSEPT_SECRETS` (JSON pointers) are left out of the item
  and, on a restore, the box's own values are kept. Empty for now: **lane 4 adds the streaming
  destinations' keys there** (or keeps them in a file of their own outside the snapshot).
- **Video stop notice:** when a subscribed stream's pictures stop, the engine's video source
  says why (`FrameSink::paused`: "Transept was turned off", "the engine is restarting", "the
  engine stopped: …", "the server is stopping", "nothing is on preview") and the hub sends it
  as `streamError` (once per reason; a client joining meanwhile gets it too). The next picture
  resumes the stream for everyone: its `stream` message again and a keyframe. The app shows
  the reason over the panel as it does for any `streamError`.

## Done: streams and recording (lane S4)

Server side; the app's Stream & record panel and Config ▸ Recording / Streaming are lane U4. API
in the protocol README, "Transept" ▸ "Streams" and "Recording" (capability `transeptStreams`);
code in `crates/vesper-switcher/src/streams.rs` and `src/api/streams.rs`.

- **How:** the engine's `ffmpeg` feature is on, but Vesper embeds the engine (`Switcher`), not
  its service, and the service's streams (`stream_add`, its destinations, health watch) are
  private to the service. So Vesper drives IDN's FFmpeg gateway (`idn_ffmpeg::gateway`) itself,
  as the engine's README describes for embedders: one `Gateway` fed by `Transept::tap(Program)`
  holds every live destination (main and backup ingest) and the program's recording; each ISO
  camera or input chosen is a gateway of its own fed by `tap_input` (`Feed::Camera`,
  `Feed::Input`), and gives way when the machine can't keep up (`give_way.rs`). The gateway gives
  reconnects, the adaptive bit rate (`adaptive_floor_mbps`), splits, pause and resume; health,
  alerts and the disk watch are Vesper's, from `Gateway::status`. The ffmpeg feature also turns
  on idn-ffmpeg's default features through the engine's dependency (capture, whep, voice).
- **Keys:** `machine/transept-streams.json`, owner-only, never in settings backups (not
  `machine/transept.json`, which is backed up: `TRANSEPT_SECRETS` stays empty), never returned
  (`keySet`, `keyHint`), never logged or audited.
- **Encoder:** the machine's H.264 encoder, GPU first, else the CPU's, as screen recordings pick
  it (`gateways::encoder_for`); reported per stream and recording. The run-time GPU → CPU swap
  inside the library isn't visible in the status.
- **CPU encoder on Windows:** the CPU H.264 path needs an FFmpeg built with
  `--enable-libopenh264` (libx264 is GPL and never shipped). The Windows server ships BtbN's
  `win64-lgpl-shared-8.1` build, pinned by `packaging/windows/fetch-ffmpeg.sh`; its configure
  line has `--enable-libopenh264`, `--enable-libkvazaar` and `--enable-libsvtav1` (checked
  2026-12-06). Keep those flags when moving the pin. On Linux, Ubuntu's FFmpeg decides.
- **Format lock:** `PUT /transept/format` answers `409` while anything streams or records.
- **Engine:** turned off stops everything; a restart is tapped again within a second.
- **Not shared with Vesper's screen gateways** (`gateways`, `/api/v1/streaming`): those record a
  Vesper screen with their own targets and keys; sharing one target list between two products
  with separate live states would confuse both. Only the URL and key helpers are shared.
- **Not done:** multi-track recordings (`tap_sound_tracks` with the stems as tracks),
  per-mix streams (since done: the vertical version, lane S8b). (Captions in the stream: lane S8a, below.) The engine library's Site Manager
  alerts aren't sent (Vesper's alerts are in the status). The stream's sound: see the stream mix
  (lane S7) below.

## Done: the stream mix (lane S7)

The owner's simple stream mix (Cantor's full mixer comes later). Server:
`crates/vesper-switcher/src/sound.rs` (the mix, meters, the feed to the gateways),
`src/transept/sound.rs` (settings in `machine/transept.json`, the engine's tap),
`src/api/sound.rs`; API in the protocol README, "Transept" ▸ "Stream mix" (capability
`transeptSound`). App: the Switcher's Stream mix strip and Config ▸ Stream sound
(`apps/transept/README.md`).

- **What the stream carried before:** the program's gateway was fed `Transept::tap(Program)`,
  the program output's frames with the engine's own stream sound. The engine starts with no
  `audio()` set; whatever its default source is, it was never chosen by Vesper and never
  carried Vesper's show sound (no engine input has it). Now the program's pictures go to the
  gateway without their sound and the mix is sent beside them as sound-alone frames with the
  program frame's stamps (`TappedFrame::sound`), which IDN's gateway documents for exactly this
  (`tap_sound_tracks`: "feed … with the program's pictures (its sound left out)"). ISO files
  keep each camera's own sound.
- **Sources:** Vesper's show sound (a tap of Vesper's program audio bus, after its master and
  soft clip, before the room's device map; queued 20–150 ms ahead and taken a program frame at a
  time), cameras' and network inputs' own sound and one sound card input, the last three from
  the engine's `tap_sound_tracks` (the card as the engine's stream sound, `audio(Card)`, on
  channels 1–2; at most 7 inputs). Each has a fader (−60…+12 dB, ramped over a frame), mute and
  solo; a master. Admins choose the sources, operators the levels. Default: Vesper at 0 dB.
- **Meters:** peak and RMS per source, master and monitor, `transeptSoundLevels` at most 10 a
  second while they change (not to `?stream=events` clients, not in `transeptChanged`).
- **Solo** is heard (follow-up, lane S7b): the monitor is the soloed sources after their
  faders (muted ones too), or the stream mix when nothing is soloed, sent as 16-bit PCM over
  `GET /transept/sound/monitor` (a WebSocket, the video socket's sign-in, operators) and played
  in the app through WebAudio behind an 80 ms jitter buffer (a backlog over 250 ms or an
  underrun starts it again at 80 ms), with a headphones button (off by default) and a volume
  kept per PC. Uncompressed (about 1.5 Mbit/s a listener): Opus would need an encoder on the
  server and a decoder in WebKitGTK; not worth it on a LAN for now.
- **The bottom row's divider** between the strip and the cameras / Stream & record panels sets
  the strip's width (kept per PC; double-click resets it; at least the master and two channels,
  the cameras keep 380 px).
- **A/V sync:** the engine's stems are lined up with the program by the engine. Vesper's sound
  goes in as it arrives (20–150 ms queue): a Vesper screen fed into a scene (`Source::Feed`) and
  its sound aren't lined up beyond that. Not measured.
- **Output limiter:** the engine's last stage (`Switcher::last_stage`) on the sound of Transept's
  own outputs is on by default there; Vesper has it off until an admin turns it on in Config ▸
  Stream sound (`outputLimiter`, kept with the mix). It isn't on the way to the streams and
  recordings, whose mix is Vesper's own.
- **Left for Cantor:** EQ, dynamics, pan, a per-source delay (the engine has `audio_offset` per
  input and the stream's `delay_ms`), denoise (`audio_denoise`), the desk's routed mix
  (`AudioSource::Routed`, `take_feed`), the program's follow-cut sound (`FollowProgram`) as a
  source, stems as recording tracks, Opus for the monitor off the LAN, loudness metering, and the
  design's channel settings dialog and strip reordering.

## Done: Transept on Cantor (lane C4)

While Vesper Cantor's desk runs on the same server, the stream is **mixed in Cantor**: its sound
is the desk's stream bus, and the Switcher's Stream mix strip shows "Mixed in Cantor", a fader
per desk channel (its send into the stream bus) and the stream bus as the master. When the desk
stops, Transept's own mix (above) is back at once; the switch is a 100 ms crossfade, nothing
restarts. Server: `crates/vesper-desk/src/stream.rs` (the desk's buses tapped, the strip's view and moves)
and `src/sound.rs` (the queue and the crossfade, the vertical gateways); API in the
protocol README, "Stream mix" ▸ "Mixed in Cantor"; the plan in `docs/CANTOR-PLAN.md`.

- **Why in process, not `switcher_feed`:** the engine's `switcher_feed` routes a desk bus to a
  switcher output over the routing matrix; its documented buses are main, aux, group and matrix
  (not the stream bus), and it needs the machine's IDN Node. Both engines run in Vesper's
  process, so Vesper taps the desk's output (`Console::output().tap`) and feeds the program's
  gateways itself, as it already does with Vesper's own sound. Asked IDN's maintainers whether
  `switcher_feed` takes the stream bus (queued); nothing here depends on the answer.
- **The vertical version:** follow mode takes the stream bus; separate mode a desk bus an admin
  picks in Config ▸ Stream sound (default Matrix 1), put on two more desk outputs.
- **Switcher outputs as desk inputs:** the engine's own (`switcher_inputs`, with the machine's
  IDN Node); Cantor's routing takes them.
- **Left:** solo from Transept's strip (the desk's solo is the engineer's headphones, lane C3),
  the desk's stream loudness (the typed meters' `stream`, `bus_lufs` place 41) on the strip, "Open in Cantor".

## Done: Stream & record and Config ▸ Streaming / Recording (lane U4)

Frontend only (`apps/transept`, and `transeptStreamsChanged` in `@vesper/client`); details in
`apps/transept/README.md`, "Stream & record", "Streaming" and "Recording".

- **Switcher ▸ Stream & record** (its own column beside Cameras): each destination with its
  state (connecting, live, struggling, reconnecting, failed), what it sends, dropped packets,
  reconnects and duration, its backup ingest, and why it struggles; the alerts (errors first,
  with how long); the recording (REC / PAUSED with its time, the file, ISO cameras) and the
  disk's time left (at the recording's real rate once it has run 30 s, else at the settings'
  `bytesPerHour`, minus the half of `minFreeGb` where the recording stops); the encoder and a
  clock. **Go live needs a ~0.5 s hold**, like Fade to black (one safety rule for both, and
  quicker than a dialog in a service); End the stream and Stop recording ask first. Ticks pick
  the destinations Go live starts (from each one's `selected`); a platform without a key says so.
- **Config ▸ Streaming:** the destinations; add / edit / remove (admins) in a dialog with the
  service (YouTube, Facebook, custom RTMP / RTMPS / SRT), the stream key **write-only** ("Set
  ••••1234", Replace or Remove; the form never holds a kept key, absent keeps it, `""` removes
  it), a backup ingest, quality (with its bit rate at the program's format), adaptive and ticked
  for Go live. A live destination can't change (disabled, the banner says why; the server's
  `409` shows in the dialog if it races). The design's YouTube channel sign-in needs a Google API
  project: a quiet note says to paste the key from YouTube Studio instead.
- **Config ▸ Recording:** file type, quality, ISO (which cameras and inputs), auto-record, folder (the default shown), the
  file names (with an example), parts by minutes or MB, the free space kept; the disk; the
  recordings list (read-only, refreshable). Saved for the next recording.
- **Not in the design's pages:** the design's recording codecs (HEVC, AV1), the vertical version,
  a stream's "delay to viewers": the server has none of them. The top bar's ON AIR / REC chips
  came with lane P1 (with the window's title, and the unsaved-changes question for the app's
  forms). Going live on a
  further destination while already live isn't offered (stop, tick, go live; or the API's list).

## Done: rundowns (lane S6)

Transept keeps its **own** rundowns (owner: not Oriel's playlists, no Planning Center import).
Server: `crates/vesper-switcher/src/transept/rundowns.rs`, `src/api/rundowns.rs`,
capability `transeptRundowns`; the protocol README's "Rundowns" has the API. App: the Switcher's
Rundown tab and the Library's rundown editor (`apps/transept/README.md`).

- **Kept** in `machine/transept.json` (so the settings backups carry them): rundowns with a name,
  an optional date and items (title, scene, notes, planned length, an optional transition).
  Admins make, change whole, reorder items, duplicate and remove them (audited).
- **The show** (operators, in memory only): the active rundown; go to an item, next, previous.
  Going to an item puts its scene on **preview** (never program); Take stays the operator's. An
  item's own transition becomes the next transition, and the one from before comes back at an
  item without one (unless the operator changed it meanwhile).
- **On air** when the item's scene goes to program (the program bus changing to it, or a cut,
  take or completed T-bar, so two items in a row on one scene work); `onAirSince` (server time)
  gives the elapsed and remaining time; **held** while program shows a scene picked by hand.
- **In use:** scenes, cameras (their own scene) and luma pattern inputs a rundown item uses
  aren't removed (`409` naming the rundown).
- **App:** the Switcher's Rundown tab (picker, LIVE / HELD / NEXT / UP NEXT / done, timing,
  notes; click to go; Page Down / Page Up anywhere, ↓ / ↑ in the list) and Library ▸ Rundowns
  (`RundownList` + `RundownEditor`: new, duplicate, delete, items from scenes, drag to reorder,
  save with field errors).
- **Not done:** the preview isn't cued with the next item by itself after a take (the design's
  canvas shows it; the engine's behaviour when preview changes mid-transition would need
  checking first); item start times of day; printing a rundown.

## Done: the vertical version (lane S8b)

Server: `crates/vesper-switcher/src/transept/vertical.rs`, `src/api/vertical.rs`,
capability `transeptVertical`; the protocol README's "Vertical version" has the API. App: Config
▸ Output's toggle, the Switcher's vertical pair, Library ▸ Scenes' Main / Vertical framing
(`apps/transept/README.md`).

- **A second mix** (`add_mix`, 1080 × 1920, `HOST (Transept Vertical)`) while the setting is on
  and the program is landscape; **vertical and square program sizes** (`1080x1920`, `1080x1080`,
  as the design's Output page lists them) have none. Its own buses (`mix_program`,
  `mix_preview`), transition (`mix_transition`), cut (`mix_cut`) and take (`mix_auto`), read
  back from the state's `mixes[]`; kept with the setting and put back at each start.
- **Its own scenes:** a second engine scene per scene with the same layers placed for the tall
  frame: by default the **centre crop** of the scene (layer crops, not `Source::Virtual`: a
  virtual shot is one input, a crop works for every layer of a scene alike), layers placed by
  hand per scene (`PUT …/scenes/{id}/vertical`). Global layers keep their pixel size and nearer
  edge. Layer show/hide follows.
- **Streams per mix:** a destination's `mix` (`main` / `vertical`) picks the program's gateway or
  a second one fed by `tap_mix`; the recording's `vertical` adds `… - Vertical.mp4` on a gateway
  of its own (as an ISO). Both carry the stream mix (lane S7): the vertical gateways are attached
  to `TranseptSound` like program's and take the vertical frames without the engine's own sound;
  the mix is stamped with each program frame's time, and the vertical frames are made from the
  same program frames. The format lock covers turning it on or off and changing its mode.
- **Preview video:** `vertProgram` and `vertPreview` on the video socket.
- **Two modes** (owner, after the lane): **follows program** (the default, the design's
  "follows program, cropped to the centre": `add_following_mix`, no second operator, no buses of
  its own, the scenes' vertical framing unused since the engine crops program's pictures) and
  **switched on its own** (`add_mix`, everything above). The Switcher shows the vertical Program
  alone while it follows.
- **Not done:** a vertical layer showing another scene shows that scene's landscape picture,
  cropped (not the nested scene's own vertical framing); the vertical scenes are on the engine's
  multiview as extra tiles (`other` in the status); no T-bar for the vertical bus.
## Done: captions (lane S8a)

Server: `crates/vesper-switcher/src/transept/captions.rs`, `src/api/captions.rs`,
capability `transeptCaptions`; the protocol README's "Captions" has the API. App: the Switcher's
captions control under Program and Config ▸ Captions (`apps/transept/README.md`).

- **Setup** (admins), kept in `machine/transept.json` with whether they are on (operators): mode
  off / closed captions / in the picture / both, the source (Vesper's live captions, or typed only),
  roll-up lines in the picture (1–3) and the quiet seconds before they clear (0–60, 0 never).
  Status: `TranseptStatus.captions` (on, the lines on now, the last line, a problem).
- **Lines:** Vesper's live captions hand every final line to Transept
  (`captions::Hub::line` → `Transept::vesper_caption`; drafts never: CEA-608 can't take a word
  back), unless the source is `manual`; operators type lines whatever the source.
- **Closed captions:** the engine's `caption` / `captions` (on, `clear_after`). How they reach the
  streams: the engine puts them on the program output's frames (`TappedFrame::captions`, IDN's
  CHANGELOG "Closed captions (switcher §S.29)"), and the program's `Gateway`, fed by
  `Transept::tap(Feed::Program)` (lane S4), puts them in the video it encodes ("the gateway puts
  them in the video", A/53 in H.264) for every live destination and the program's recording. ISO
  camera recordings carry none (a camera's own picture). The engine's closed captions are always
  two roll-up rows (no setting); "lines" applies to the picture.
- **In the picture:** an engine title input (`Source::Title`, not a library input) drawn as a
  dark band of the last lines at the bottom, and a global layer of it (`CAPTIONS_GLOBAL`, outside
  the library's numbers) sent on top of every scene's layers (in a scene with all 16 layers it
  takes the top one's place), shown while on. Cleared after the quiet seconds (a thread that lives
  while a clear is due).
- **Not verified here:** whether every H.264 encoder the gateway may pick writes the A/53 captions
  (VA-API, NVENC, OpenH264 through FFmpeg): IDN's encoder trait says "put in the video by encoders
  that can". Reading them back from a real stream (ffprobe / a player with CC) is a check for the
  combined run. The engine's caption title input may show as a tile in the multiview.
- **Not done:** `captions_from` (the engine reading an IDN "Captions" text source itself) isn't
  used: Vesper hands lines in process; a caption style setting (font, position) for the band;
  translations into a second caption channel.

## Done: Stream Deck keys and MIDI pads (lane T5)

App only (no server change): Config ▸ Controllers in Transept, Oriel's Settings ▸ Controllers on
the same code. The devices (Stream Decks over USB HID, MIDI inputs and pad lights, key images) are
the crate `vesper-controllers`, which both apps' shells wrap in the same Tauri commands; the
mapping model (decks, pages, MIDI learning, press flash, export and import) is
`@vesper/client/controllers`. Each app keeps its own actions and mappings (local storage, this
computer only).

- **Actions** (`apps/transept/src/lib/controllerActions.ts`): preview input N (the Nth scene, as
  the keys 1–9), a scene to preview, cut, auto (take), fade to black, a camera preset (a camera, or
  the camera of the scene on preview), go live / stop (the destinations ticked for Go live),
  record start / stop, captions on / off, a global layer shown / hidden, deck pages. They go
  through the Switcher's own requests, for operators and admins only.
- **Hold:** fade to black, going live or stopping, and stopping a recording go only after the key
  or pad is held 0.5 s (the Switcher's fade-to-black rule; the key shows an amber ring meanwhile).
  A MIDI pad's release is its note off, or a control change going below 64; a program change can't
  hold, so it doesn't run those.
- **Feedback:** keys with a scene show tally (red background and ring on program, green on
  preview); go live, record and fade to black light red while on; captions, a shown global layer
  and a running take light green. MIDI pads with lights follow the same state.
- **Linux:** the Transept .deb installs its own udev rule
  (`60-vesper-transept-streamdeck.rules`, same contents as Oriel's) and depends on `libasound2`.
- **Not verified here:** the Tauri shells weren't built in the lane (the combined run builds them);
  with a real Stream Deck and MIDI controller. Oriel and Transept running on one computer both
  open the same decks (each draws its own keys): one app per deck is the operator's choice for now.

## Done: tally and the recording disk's time left (lane T6)

- **Tally from the engine:** the engine's state already says, per input, whether it shows on
  program (on air) or on preview, itself or through a scene (its `inputs[].program` /
  `preview`: shown layers, nested scenes, global layers). The server maps those to Vesper's IDs
  and sends them as `SwitcherStatus.tally {program, preview}` (cameras, inputs and scenes, each
  list sorted; nothing on the vertical version's switcher). No tally is worked out in Vesper.
- **The app's tiles:** a red border on program, green on preview, on the Switcher's scene tiles
  (a camera's own scene also when its camera is a layer of the scene there), the Cameras
  panel's camera chips, and Library ▸ Inputs / Scenes thumbnails and an input's picture
  (`tallyOf` / `sceneTally` in `src/lib/switcher.ts`; `Thumb`'s `tally`).
- **Camera tally lights: not offered.** The engine's README and public doc comments document no
  tally output for PTZ control (no VISCA tally lamp command); they say the engine tells tally
  to its network *sources* itself (the tally message on the source's own connection), so a
  network camera that shows tally from that lights already, without a Vesper setting. A
  per-camera "Tally light" option waits for the engine to document a camera tally output.
- **Disk:** `TranseptDiskStatus` gains `secondsLeft` (the free space less the half of
  `minFreeGb` where a recording stops, at the running recording's own rate over every file once
  it has run 30 s and isn't paused, `atCurrentRate`; else at the settings' `bytesPerHour`) and
  `low` (under 10 minutes, `TRANSEPT_DISK_LOW_S`, or less free than a recording needs). Free
  space comes from `vesper_codex::disk::space` (statvfs / `GetDiskFreeSpaceExW`, already in the
  tree). Stream & record shows it and warns under 10 minutes; Config ▸ Recording says so too.
  The app no longer works the time out itself.

## Done: scene thumbnails and the multiview's layout (lane T7)

Capability `transeptThumbs`; the protocol README's "Multiview" (Transept) has the API.

- **Scene thumbnails** (`crates/vesper-switcher/src/transept/thumbs.rs`,
  `GET /api/v1/transept/scenes/{id}/thumbnail`): the engine's `scene_jpeg`, 320 wide, kept per
  scene; drawn again at most every 3 s while unchanged, or 0.5 s after the scene's layers or the
  global layers changed (one drawing at a time; never one from an earlier engine). Any paired
  client, `ETag` / `304`. The engine keeps a scene's inputs in use at a thumbnail's size for 5 s
  after each drawing, so asking every few seconds shows them live.
- **App:** a scene without a live multiview tile (the Switcher's scene buttons, Library ▸ Scenes)
  shows that drawing, asked for every 3 s while on screen (not while scrolled away or the window
  hidden) and 0.6 s after its look settles; drawn from its layers until it arrives.
- **Multiview layout** (`crates/vesper-switcher/src/transept/multiview.rs`,
  `PUT /api/v1/transept/multiview`, admins): `all` (the engine's own), `scenes`, `cameras` or
  `buses` (preview and program only), made with the engine's `default_layout` geometry for the
  scenes or cameras chosen; kept in `machine/transept.json`, handed to the engine
  (`set_multiview_layout`) at once, at each start and whenever scenes, cameras, inputs or the
  scene order change. App: Config ▸ Output's Multiview card (the design has no place for it).
- **Not done:** a layout of the app's own drawing (tiles placed by hand), labels and tally
  borders switched off per tile, mixes on the multiview.

## Release notes (draft)

- PCs where Oriel was paired without the Launcher must pair again and get their role set again
  (the PC's keys are now kept per app; the old Oriel-only key isn't read).

## Later lanes

Each entry lists what the engine already offers, per its README at v0.4.7-Beta46.

### 3. Scenes, titles and graphics (server side and the Library UI done: see above)

- **Engine:** scenes of up to 16 layers (`scene_items`; placed, cropped, turned, faded, blended,
  bordered; nesting up to 4 deep), layers shown and hidden with fades
  (`scene_layer_visible`), global layers (`set_global_layer`, for a logo or captions), titles
  (`Source::Title`, `set_title`, fields, clocks, timers, data from CSV, JSON or RSS), filters
  (chroma, colour and luma keys, masks, LUTs, colour correction), slideshows, stills and
  `Source::Feed`, which takes a picture the host renders with no network hop. Also virtual PTZ
  shots (`Source::Virtual`, `virtual_view`), setups saved by name, undo and redo, triggers, and a
  show (cue list).
- **Vesper:** feed Vesper's own screens (lyrics, lower thirds) into Transept as
  `Source::Feed` inputs. Scenes and titles are Vesper documents the Codex carries (done, lane
  T3).

### 5. Captions (done: lane S8a, below)

### Also offered, not yet planned

The engine also has these features, which no lane uses yet:

- the stream's sound from the program (following cuts) or a routed desk mix, with gain, delay
  and denoise (the stream mix uses its cards and inputs, above);
- the engine's monitor with solo and meters (the stream mix's meters are Vesper's);
- desk integration with `idn-mixer`;
- screens and a virtual camera;
- starters;
- Planning Center import into the show.

## Preview video in the app

The Transept app shows Program, Preview and the inputs as real H.264 video that the server
encodes and sends over its WebSocket, aiming at ≤ 200 ms glass to glass on a LAN. Decided by a
throwaway test (V0, 2026-12-06; not in the repository) on Ubuntu 26.04 with WebKitGTK 2.52.6
(the `webkit2gtk-4.1` the Linux app runs on) and GStreamer 1.28, and in Playwright's Chromium
148 headless as a stand-in for WebView2. WebView2 itself couldn't be run (no Windows here).

### What the test found

| | WebKitGTK, plugins base + good only | WebKitGTK + `gstreamer1.0-libav` | Chromium 148 |
|---|---|---|---|
| `VideoDecoder` defined | yes (feature `WebCodecsVideo` on by default) | yes | yes |
| `isConfigSupported` avc1.42E01F / 4D401F / 64001F / 640028 | **no** (no H.264 decoder) | yes | yes |
| … with `prefer-hardware` | no | yes (the hint is ignored: it is the same software decoder) | no (no GPU in headless) |
| VP8 (`vp8`) | yes (libvpx is in plugins-good) | yes | yes |
| Real decode, Annex B, no `description` | — | 90/90 frames, all profiles | 90/90 frames, all profiles |
| Real decode, AVCC + `avcC` `description` | — | 90/90 frames | 90/90 frames |
| MSE `isTypeSupported('video/mp4; codecs="avc1…"')` | no | yes, and fMP4 played | yes, and fMP4 played |
| `RTCPeerConnection` | **undefined** (Ubuntu's WebKitGTK has no WebRTC) | undefined | defined |

Decode latency, `decode()` to the output callback, frames fed at 30 fps (testsrc2, libx264
`zerolatency`, no B-frames, GOP 30; libx264 only made the local test files), median / p95 / max
in ms. WebKitGTK rounds `performance.now()` to whole milliseconds.

| Stream | WebKitGTK + libav (CPU) | Chromium (CPU) |
|---|---|---|
| 1280 × 720 Baseline | 2 / 3 / 7 | 1.5 / 1.8 / 13 |
| 1280 × 720 Main | 3 / 5 / 6 | 2.1 / 2.7 / 4.8 |
| 1280 × 720 High | 3 / 4 / 6 | 2.1 / 2.7 / 3.3 |
| 1920 × 1080 High | 7 / 8 / 13 | 2.9 / 3.7 / 7.5 |
| 2 × 720p Main + 6 × 640 × 360 Main at once | 3–8 / 5–10 / ≤ 34 | 0.7–1.9 / 1–2.6 / ≤ 30 |

All eight streams at once decoded in real time in both. The log's warning that `h264parse`
(plugins-bad) is missing didn't stop decoding.

### Decision

- **Method: WebCodecs.** One `VideoDecoder` per stream, `{codec, optimizeForLatency: true}`,
  `hardwareAcceleration` left at `no-preference` (WebKitGTK ignores it and headless Chromium
  refuses `prefer-hardware`), no `description` (so Annex B). The decoder's output callback keeps
  only the newest `VideoFrame` (closing the one it replaces); `requestAnimationFrame` draws it to
  a canvas (`drawImage`) and closes it. If `decodeQueueSize` passes 2, drop delta frames until the
  next keyframe; on a decoder error, `reset()`, configure again and wait for a keyframe.
- **MSE is not the fallback:** on Linux it needs the same GStreamer decoder as WebCodecs and adds
  buffering (0.5–1 s). **WebRTC is out:** Ubuntu's WebKitGTK has no `RTCPeerConnection`, and it
  would add ICE/DTLS/SRTP to the server for nothing a LAN needs.
- **Secure context:** WebCodecs needs one. The test page ran on `http://localhost`. U1 checks
  early that `isSecureContext && "VideoDecoder" in window` holds in the app on both platforms
  (`tauri://localhost` on Linux, `http(s)://tauri.localhost` on Windows).

### Wire format (for lane SV)

- **Socket:** a second WebSocket on the same port and TLS with the same sign-in,
  `/api/v1/transept/video?token=<key>`, so a 100–200 KB keyframe never queues a cut or an event
  behind it on a weak Wi-Fi link. (Binary messages on `/api/v1/ws` beside the JPEG previews would
  also work; the separate socket keeps head-of-line blocking off the control path.) The client
  sends JSON text messages, the server binary ones.
- **Subscribe:** `{"type":"subscribe","streams":["program","preview","inputs"]}` is answered per
  stream with a text message `{"type":"stream","stream":"program","generation":1,
  "codec":"avc1.4D401F","width":1280,"height":720,"fps":30}`. A new `generation` (format change,
  engine restart) means reconfiguring the decoder. The codec string is `avc1.` plus the SPS's
  bytes 1–3 in hex (profile, constraint flags, level), which the client can also read itself.
- **Binary message:** a 24-byte little-endian header, then one access unit in Annex B (start
  codes), with SPS and PPS before every IDR so any keyframe starts a decoder:

  ```text
  offset  size  field
       0     1  header version (1)
       1     1  stream: 0 program, 1 preview, 2 inputs
       2     1  flags: bit 0 keyframe (IDR), bit 1 discontinuity (frames were dropped before this one)
       3     1  reserved (0)
       4     4  generation, u32
       8     8  frame sequence, u64 (grows by 1 per encoded frame of the stream)
      16     8  the engine's frame time in µs, u64 (for a latency readout)
      24     …  access unit, Annex B
  ```

- **Encoding:** H.264 Main, **no B-frames** (they add reorder delay), low-latency tuning, a steady
  bit rate (about 3–4 Mb/s for 720p30). Program and Preview at the engine's format (1280 × 720 at
  30 fps today); 1080p decodes fine too (7 ms on the CPU in WebKitGTK). GOP 2 s, plus an IDR forced
  on the next frame when a client joins or is resumed after a drop (at most one per 250 ms), so
  joining shows a picture within a frame or two. One encode per stream is shared by every
  subscriber, as for the JPEG previews; nothing is encoded while nobody subscribes.
- **Inputs strip:** one stream of the engine's multiview (`multiview_output`), which the client
  crops into tiles, rather than one encode per input. Per-input 640 × 360 streams decode fine too
  (above) if the strip needs them later.
- **Slow clients:** when a client's send queue holds more than about 3 frames of a stream, the
  server drops that stream's frames for it until the next keyframe, which carries the
  discontinuity flag. The queue never grows.
- **Budget:** composite (≤ 33 ms) + encode with low-latency settings (one frame on the CPU, less
  on a GPU) + LAN (< 5 ms) + decode (2–8 ms measured) + the next vsync (≤ 17 ms) ≈ 60–100 ms on top
  of the camera's own delay, inside the 200 ms aim. Not measured end to end here.

### Packages

- **Linux (`.deb`):** besides Tauri's `libwebkit2gtk-4.1-0` and `libgtk-3-0`, **Depends:**
  `gstreamer1.0-plugins-base`, `gstreamer1.0-plugins-good`, `gstreamer1.0-libav` (the H.264
  decoder `avdec_h264`, from Ubuntu's universe; it uses the system's `libavcodec`). **Recommends:**
  `gstreamer1.0-plugins-bad` (`h264parse`, and the `va` plugin for VA-API hardware decoding,
  not tested here). The test passed with exactly `gstreamer1.0-libav` added to base + good.
- **Windows:** nothing extra; the Evergreen WebView2 runtime decodes H.264 through Media
  Foundation, with the GPU where there is one. Unverified here. Windows N editions without the
  Media Feature Pack may lack H.264: the app checks.

### Fallback

At start the app calls `VideoDecoder.isConfigSupported` for the stream's codec. If it says no,
each video panel shows why (on Linux: "Install gstreamer1.0-libav for live video") and falls back
to JPEG pictures at ≤ 15 fps through the existing live preview path (`subscribePreview`-style
binary JPEGs, or the engine's `multiview_jpeg()`), which needs no decoder. VP8 would decode with
plugins-good alone, but a second encoder on the server for that case isn't worth it.

### Server side (lane SV, 2026-12-06)

Done in `crates/vesper-switcher/src/video.rs` (the hub, encoders, JPEG, a test pattern)
and `src/api/video.rs` (the socket); the wire format is in the protocol README,
"Transept" ▸ "Preview video" (capability `transeptVideo`). Owner's choice: the separate socket.

- **The JPEG fallback** is the same socket with `"format": "jpeg"` on `subscribe`: the same
  header and stream messages, one JPEG per message, at most 15 a second, from the same frames.
  It works where no H.264 encoder opens.
- **Encoder:** IDN's `Ffmpeg::h264` (the GPU's H.264 encoder through the system FFmpeg, else
  OpenH264); a machine where only libx264 is left gets a `streamError` instead (the JPEG format
  still works). IDN's encoder API doesn't take a profile: the stream is the encoder's profile,
  which the codec string carries: VA-API on the AMD test box gives High, `avc1.640C1F`.
  WebCodecs decodes Baseline, Main and High alike (the test above), so High is kept.
- **Pictures in** through a `FrameSource` trait (Y'CbCr planes as IDN's taps give them, size,
  rate, the engine's frame time and its generation). `NoSource` (every stream says why it
  has no pictures) is there until the engine's source below is set.
- **The engine as the source** (`transept_video/engine.rs`, set at the server's start):
  program is the program output's tap, preview the tap of the scene on preview (tapped again
  when it changes), both tapped again at each engine start (the pictures' generation). The
  `inputs` stream is the engine's multiview JPEG (960 × 540) read 15 times a second, decoded and
  encoded again only when it changed: each read keeps the engine drawing it for 5 s, so nothing
  is drawn while nobody watches. A tap per camera scaled into a strip here would be one
  full-size picture (1080p on the GPU) per camera at the program's rate, scaled on the CPU:
  many times the work, and without the multiview's labels and scenes. Its cost: at most 15
  pictures a second, through a JPEG.

## Previews as IDN media (lane M2)

On the site's LAN the Transept app receives Program, Preview and the multiview as **IDN media**
through the PC's IDN Node instead of the video socket's H.264/JPEG; the vertical streams, the
meters and everything else stay on the sockets. Off-site media (through IDN's site entry point)
is not part of this: off site the app uses the socket as before. Capability `transeptIdnMedia`;
the wire is in the protocol README, "Transept" ▸ "Previews as IDN media".

- **Server** (`crates/vesper-switcher/src/transept/media.rs`): the sources are the switcher
  engine's own outputs, named as IDN names them: the program `HOST (Transept)` (announced while
  there is a scene), the preview bus `HOST (Transept Preview)` (`preview_output`, on from the
  engine's start: the engine has no switch for it at run time) and the multiview
  `HOST (Transept Multiview)` (`multiview_output`, turned on by the first client that holds it
  and off when the last lets go; an engine started meanwhile sends it from its start). The video
  socket carries the request and the answer: `subscribe` with `format: "idn"` → `idnSource`
  (the source's full name and port) or `streamError` (why not); a hold lasts while the stream
  stays subscribed so. IDN encodes an output only for its receivers, at the size each asks for,
  so the receiver's `max_size` is the low-resolution preview profile and nothing is encoded
  while nobody receives; on the server's own machine the receiver reads the output's
  shared-memory rings (`machine/1`), with no encode at all.
- **App shell** (`apps/transept/src-tauri/src/media.rs`): connects to the PC's IDN Node (the one
  the Launcher hosts for the PC's link, its endpoint in `LauncherLink.nodeEndpoint`; else the
  machine's own, which a Vesper server or Mosaic Display on the PC hosts on the machine's
  endpoint) and opens one IDN input per stream with the Node's `secure_config` and
  `link_config` (the site's encryption), asking 960 × 540 for Program and Preview and
  1280 × 720 for the multiview. Each picture is turned into I420 (nearest samples, fitted inside
  that size) and sent to the webview as raw bytes on a Tauri channel behind a 32-byte header
  (stream, size, the source's frame time, when it was handed over); the webview says when it
  drew it (`media_ready`) before the next is sent, so nothing queues.
- **Webview** (`apps/transept/src/lib/media.ts`, `videoClient.svelte.ts`): makes a WebCodecs
  `VideoFrame` of the I420 samples (`format: "I420"`) and draws it on the panel's canvas, the
  same path as the H.264 decoder's frames.
- **Why this way:** an IDN input hands over decoded pictures (SpeedHQ is decoded by the library;
  compressed video only reaches an input that brings its own decoder), so feeding WebCodecs
  H.264 would mean encoding every picture again in the app. Raw I420 at preview size over Tauri's
  IPC protocol (a fetched `ArrayBuffer`, no JSON) and a `VideoFrame` cost a copy and a GPU
  upload: about 0.8 MB a picture at 960 × 540.
- **Fallback, automatic and for good** (until the window opens again): no IDN Node on the PC
  (or the Node holds the app back), a receiver that fails, a source that shows no picture within
  6 s of being opened or stays lost that long, or a web view that can't make the frame → every
  stream that came as IDN media is subscribed as `h264` (or `jpeg`) on the socket. A stream the
  server has no source for yet (Transept off, nothing on program) is asked again every 3 s
  without falling back; so is one whose source goes away while it is received: the server looks
  at the sources a client holds every second and lets go of one whose engine stopped or started
  again (or the program taken off the lists) with a `streamError`. The browser build and servers without the capability use the socket.
- **Status for support:** each live panel's heading says "IDN media" or "web previews" and the
  pictures' age when drawn (median of the last 30: now against the frame time the server stamped,
  so as good as the two clocks agree; the same readout for both paths). The reason for web
  previews is the label's tooltip.
- **Latency:** not measured here (no end-to-end run in the lane); the readout above measures it
  in place, for both paths.
- **Tests:** server `transept_video::the_previews_are_offered_as_idn_sources` (the `idnSource`
  answers, a picture from the preview's source, the multiview held and let go) and the unit tests
  in `transept/media.rs`; the shell's `media` unit tests (I420 conversion, the header, a
  synthetic IDN source received in-process); vitest `media.test.ts` and `videoClient.test.ts`
  (the IDN subscribe, every fallback, the retry).
