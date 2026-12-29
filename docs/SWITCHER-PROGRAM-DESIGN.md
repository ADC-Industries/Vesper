# The switcher program: design
For `docs/PROGRAMS-PLAN.md`, step "switcher". The owner decided the open questions on 2026-12-28 (§9): build now.
Written on 2026-12-28 from reading the code;
line numbers are that day's. Nothing was built, run or measured for it. "Read" marks what the code says, "assumed" what
nobody has checked, "measured" a number from an earlier document. IDN Open Protocol was read only through its README
and public documentation comments (0.4.57, Beta92).

Paths are under `crates/vesper-server/src/` unless they start with `crates/`. "Switcher" is the engine behind the app
Vesper Transept: cameras, scenes, program and preview, captions layer, sound, streams and recordings. "Control",
"display", "desk" and "node" are the other programs; the "starter" starts them all.

## 0. Decisions in short
1. **The desk's pattern, not the display's.** The switcher program keeps its own state and serves its own API; control
   checks rights, writes the audit and passes requests on. Paths and bodies stay, so no app changes.
2. **Cut at the trait that exists.** Transept's code never names `Shared`; it reaches the server through
   `transept::Host` (five calls) and a `Discovery` given at each start. That trait grows to hold the streams and sound.
3. **The switcher talks to display, desk and node directly**, so control is in the way of no picture, sound or caption.
4. **One GPU device in the program, made once.** The machine then has three: display, control's drawer, switcher.
5. **A crash of control, display, desk or node does not end a stream or recording.** A camera that is not in use can be
   kept connected through it too: a setting per camera, off by default (step 1).
6. **After its own crash** scenes, cameras and layers already come back from Vesper's own file. Streams and recordings
   do not; a small, separate part (step 5) starts them again if they ran in the last 5 minutes, the recording in a new
   file, with a notice.
7. **The recordings and streams of Vesper's screens moved last** (step 6, built): one file through a display crash.
8. **Build now.** Most of the work is the split, needed whatever IDN's next release does. Only the resume part of step 5
   could become superfluous.

Steps 1–6 are about 2,600–4,000 new or changed lines, plus about 18,500 lines moved between crates. The largest risk is
step 4.

## 1. Where to cut
### 1.1 What there was before step 2 (read)
Steps 2 and 3 are built: all of this is in `crates/vesper-switcher` now, the server's side in `TranseptHost`
(`crates/vesper-server/src/lib.rs`) and `src/api/transept.rs`. The names below are the old ones.

| Part | Where | Lines, about |
|---|---|---|
| Engine, scenes, documents, captions, vertical | `transept.rs`, `transept/` | 9,300 |
| Streams and recordings of the program | `transept_streams.rs` | 2,100 |
| Sound, from Vesper and the desk | `transept_sound.rs` | 1,000 |
| Preview video and monitor sockets | `transept_video.rs`, `transept_video/` | 1,800 |
| API routes | `api/transept*.rs` | 2,600 |
| Tests | `crates/vesper-server/tests/server/transept*.rs` | 7,000 |

All of it runs in control. A crash of control (an import, a sync, a bad request) therefore ends the stream today.

What ties it to control:

| Tie | Where | What becomes of it |
|---|---|---|
| Screens as inputs, screen names, still paths, reading and writing library documents | `transept::Host`, `transept/library.rs:58`; implemented in `lib.rs` (`TranseptHost`) | the trait stays, with a remote implementation |
| Discovery, node, GPU at each start | `lib.rs:655` `transept_discovery` | node: a client of the switcher's own; GPU: its own; the rest: facts from control |
| Collection scenes and titles after an edit | `lib.rs:706` `transept_follows` | control sends the whole set |
| Captions | `display_link.rs:562`: display → control → switcher | display → switcher directly |
| Vesper's sound, screens | `programs/sound.rs` `Lender`; `crates/vesper-display/src/lent.rs` | unchanged: works for any program with a connection to the display |
| The desk's buses | `desk_link.rs` `tap_buses` | the same, over the switcher's own connection to the desk |
| "Is something live?" | `service_on.rs:62`, `codex/server.rs:119` | asked of the last status heard; see §1.4 |
| Reload after a settings restore | `codex/server.rs` `reload_restored` | a call |
| Document checks | `check_scene_doc`, `check_title_doc`, used by `showdocs.rs` | pure functions; control keeps using them from the crate |
| Encoder choice, file names, hiding of stream keys, free disk space | `crate::gateways`, `vesper_core::disk` | the gateway helpers move to a shared place |

### 1.2 Two patterns
| | The desk's | The display's |
|---|---|---|
| Who owns the state | the program | control |
| What control sends | requests as people make them, a few facts | the whole show state on every change |
| Apps' requests | passed on unchanged | answered by control |
| Fits when | the program decides for itself | the program only carries out |

The switcher owns its state already: program and preview, scene numbers, layers and its own files
(`machine/transept.json`, `machine/transept-streams.json`). The display's pattern would mean inventing a second copy of
that in control, and a rule for which copy wins when a transition ends by itself. **Pick: the desk's.**

A new crate `crates/vesper-switcher` holds the parts of the table in §1.1, its routes and its table of rights. Like
`vesper-desk` it does not depend on `vesper-server`, so the compiler proves that it cannot reach `Shared`.

### 1.3 What crosses, which way, how often
| What | Way | How often | Size |
|---|---|---|---|
| App requests `/api/v1/transept…` | control → switcher | as people click; a T-bar drag tens a second | small |
| Status changed; streams changed; sound levels | switcher → control | ≤ 25/s; ≤ 1/s; ≤ 10/s (today's limits) | small |
| Preview video, monitor sound (sockets) | switcher → control → app | all the time while open | about 3.5 Mb/s a stream at 720p30, 1.5 Mb/s a listener |
| Facts: site, names, settings the engine starts with | control → switcher | on change, whole | a few KB |
| Collection scenes and titles, with resolved picture paths | control → switcher | on change, whole | KB to a few hundred KB (assumed) |
| Document writes, reload after restore | calls with a time limit | rare | small |
| Notices, members' status | switcher → control | on change | small |
| Screens and Vesper's sound | display → switcher | every frame; every 10 ms | IDN same-machine sources, not our connection |
| Captions | display → switcher | a few a second | text |
| Buses | desk → switcher | every block | IDN same-machine source |
| Names, membership, clock | node → switcher | on change | small |

Only the preview sockets are new load on control: today control encodes them, then it only copies them.

### 1.4 Rights
Control checks who asks, as for the desk (`access::ROUTES` and `need()`), and passes the caller on in a header the
switcher accepts from control only. Three rules depend on the switcher's state and must be decided there, under its lock:
- someone with the Titles right only may change a title input, not a camera (`title_or_admin`,
  `api/transept_library.rs`): the header carries the role, the switcher decides;
- the picture format does not change while something is live (`transept_streams.busy()`);
- IDs of new things are made in the route today so that the audit names them. The switcher's answer gives the ID, and
  control writes the audit from it.

Sockets are rechecked by control and closed when a right is taken away, as the desk's are.

**When control asks "is something live?" and the switcher does not answer**, control takes the last answer. If that was
yes, it goes on refusing what would end a stream (a restart for an update, a restore) until the switcher answers or the
operator confirms.

## 2. What it needs of the others, and what happens without them
### 2.1 Start
Like the desk, it waits up to 10 s for control's facts, then for the node, then starts with what it kept. Kept in its
folder: facts, collection scenes and titles, resolved picture paths. No stream key is copied anywhere; keys stay in
`machine/transept-streams.json`, readable by the owner only. Vesper's settings files stay where they are, so an older
version still finds them.

**Tokens** of people and apps never reach the switcher. It has the private key the starter gives every program, and
takes its site membership from the node itself.

### 2.2 Macros
A macro can start and stop recordings and streams of a *screen* (`CaptureOperation`, run by the switcher's gateways).
**No macro reaches Transept's own streams or recording today.** Since step 6 control sends these operations to the
switcher (`POST /switcher/capture`); a macro run while the switcher is away gives a notice and is not carried out later.

### 2.3 When another program is away
| Away | Stream, recording | Pictures | Sound | Not possible meanwhile |
|---|---|---|---|---|
| Control | go on | cameras in use and screens go on; captions too, once direct | goes on | operating Transept; library edits; preview in the apps |
| Display | go on | a Vesper screen used as an input keeps its last picture | Vesper's sound is silent, the rest goes on | new captions |
| Desk | go on | not affected | Transept's own mix takes over with a 100 ms crossfade, as today | mics that are only on the desk |
| Node | go on | what is connected and in use, or set to "Keep connected", stays | goes on | connecting anything new by name |
| Site Manager, network | go on; a stream to the internet reconnects by itself | as node | as node | as node |
| Switcher | **end**, then come back (§4) | the screens and the projector are not affected | the desk is not affected | everything in Transept |

**"Keep connected", a setting per camera (step 1; decided: optional, off by default).** An input that no scene on program
or preview uses is let go about 10 s later, and has to be found again when it is next used. While the node is away it
cannot be. Vesper asks the engine to hold an input (`keep_active`) only for its own screens (`transept/library.rs:868`,
`926`). With the setting off, a camera goes on as today. With it on, Vesper asks for that camera too:
- **Good for:** a camera you must be able to cut to at any moment. Its picture is there at once, also while the part that
  finds cameras by name is restarting.
- **Costs:** the camera's picture is received and decoded all the time, not only while it is used: the network load of
  one more camera (IDN and NDI-compatible full-size pictures are 100 Mb/s and more each) and some processor time. With
  many cameras, or on Wi-Fi, leave it off for those that can wait a moment.

Without it, a camera on program or preview still stays connected through a crash of the node.

**Two at once.** A switcher that restarts while the node is away cannot find cameras by name, so their places stay empty
until the node is back; screens, stills and the stream itself come back. Remembering each camera's last address would
help; left out until someone needs it.

## 3. The GPU
**The rule** (`crates/render/src/lib.rs`, "One GPU device per process"): make one device, never destroy it. Making and
destroying devices at the same time crashes inside the Vulkan loader.

| Program | Uses it for |
|---|---|
| Display | screens, video |
| Control (the drawer) | thumbnails, editor pictures, exports, signage stills. Bursts; nothing live |
| Switcher | putting layers together at the program's rate, multiview, vertical mix, encoding |

- **Today** the engine gets control's device through `render::process_device()`, which only gives out a device that a
  renderer made. The switcher has no renderer, so `render` gets one more public function that makes the process's device.
- **Leaving it to the engine is wrong for us:** with no device handed over it opens its own at each start, and Vesper
  restarts the engine for a change of format. That is the make-and-destroy pattern the rule forbids.
- **The default format depends on it** (1080p30 with a hardware GPU, else 720p30). The new function must give the same
  answer as today's path, or a machine would change format with the update.
- **Memory.** Measured for the display split (`docs/DISPLAY-PROGRAM-DESIGN.md` §8.5): 184 MB of video memory in the
  display and 154 MB more in control. The switcher's own pictures move with it and cost nothing extra. The third device
  is extra: **at most about 150 MB (assumed from that 154 MB, which includes the drawer's fonts and caches, so probably
  less).** Control keeps its own.
- **Time.** Switcher and screens have been in different processes since the display split, so they compete for the GPU
  already. This split only separates the switcher from the drawer: an export can no longer hold the switcher's queue,
  but still shares the hardware. IDN's README gives 4.0 ms of GPU time a frame for 1080p on a Radeon 680M.

The memory of the third device is the price of the split. On a machine with little video memory shared with the system
it is not nothing; experiment E2 measures it before step 4.

## 4. Its own crash
### 4.1 What comes back today (read)
`start_engine` (`transept.rs:1227`) rebuilds everything from Vesper's own file at every start.

| Comes back | Does not |
|---|---|
| cameras and their control, stills, screens, titles | live streams |
| scenes, layers, transition, captions layer | the recording: running, paused, per-camera files, vertical |
| what was on program and preview | fade to black, T-bar position |
| vertical mix, buses | the place in the rundown; solo and monitoring |

Within one process Vesper also reconnects its streams and recordings after an engine restart (`tap_again`), in the same
file. That does not help after a crash of the process.

### 4.2 What to add
- **A mark** beside the settings, written on every change and renewed while live: the IDs of the live destinations, how
  the recording runs, fade to black. Never a key or an address. The desk has the same idea in
  `machine/cantor-running.json`.
- **At the start,** if the mark is fresh (decided: 5 minutes, as the desk's): fade to black first, then program and
  preview, then streams, then the recording in a **new file** with the next part's name. A notice says so.
- **An orderly stop clears the mark**, so a stream ended on purpose never starts by itself. One case needs care: a
  program whose starter is gone stops "as if told to" (`crates/vesper-programs/src/duty.rs`). Then the mark must stay,
  or a crash of the starter would end the stream for good.
- **A guard against crashing in a loop:** after the third early end in a row, start with cameras and scenes but without
  streams and recordings, with a notice. The starter waits 0, 1, 2, 5, 10, 30 s between tries.
- The old file stays readable: recordings are fragmented MP4 and lose at most the last fragment (IDN README; the display
  relies on it today).

What viewers see: the platform holds the last picture or shows its own waiting picture, and goes on if we reconnect
within its own time limit. **Those limits are not known to this design** and differ by platform.

**As built** (`crates/vesper-switcher/src/again.rs`, the only place): the mark is `machine/transept-running.json`, renewed
every 30 s. A run shorter than a minute is an early end. Fade to black alone comes back too. The new file has the time it
began in its name. For 15 s after going live again a destination's trouble is no alert: an SRT server that still holds
the dead connection refuses the first try. The rundown's place, solo and monitoring do not come back. Since step 6 the
same mark also says which screen is recorded and which targets stream which screen (IDs only), with the same rules and
a notice of its own; both are given up together.

### 4.3 What IDN's next release would make superfluous
IDN plans to resume what was on air, streams and recordings by itself; there is no date.

| Work | Lines, about | Superfluous then? |
|---|---|---|
| Steps 1–4 and 6: the split and the gateways | 2,300–3,600 | no |
| Step 5: notice, guard, fade to black, rundown place | 50–100 | no; Vesper decides *whether* to go live again |
| Step 5: starting streams and recording again | 200–300 | **perhaps** |

"Perhaps", because Vesper does not use the part of IDN most likely to get it. IDN has a complete service
(`service::Service`) with saved setup, streams and recordings. Vesper embeds the bare engine (`Switcher`) with its own
setup file and one `Gateway` per output. If the release teaches only the `Service` to resume, Vesper gains nothing without
giving up its own setup file, which is a larger change than what it would save. **Ask the IDN maintainers now which of
`Switcher`, `Service` and `Gateway` will resume, and whether an embedder can say no.**

### 4.4 Now, partly, or wait?
**Now.** About nine tenths of the work does not depend on the release. After step 4 without step 5, a control crash no
longer ends a stream, and a switcher crash ends it just as a control crash does today: better, never worse. Step 5 is
separate and last before the gateways, so if the release is out by then, it shrinks.

An honest reason to wait would be different: the split protects the stream from *control's* crashes, and no count of how
often control crashes during a service exists. The case rests on design (control does the most varied work, the stream
the least forgiving), not on crash numbers.

## 5. The recordings and streams of Vesper's screens
### 5.1 Before step 6
The display program recorded and streamed a *screen* itself: its newest picture at a steady rate, the sound at the
moment it is *heard*. After a display crash the recording was back after 0.55–0.70 s, in a new file (measured).

### 5.2 What had to change
| Difference in the lent screen and sound | Consequence | Now |
|---|---|---|
| Lent sound was sent when it is *mixed*, without the time it is heard; a lent picture up to a frame before it is shown | nobody taking them could line them up | both carry their time as the timecode; a picture leaves when it is shown |
| A still screen is sent again only every 200 ms | gaps in the file | fed at the screen's own rate, the last picture repeated |
| The display is away: no picture, no sound | by default the gateway cuts a stop of over 0.5 s out of the timeline | the last picture and silence go on |
| The screen has transparency | wrong edges | put over black first |
| Odd sizes; a screen's size changes | encoder refuses or restarts | an odd width loses its last column; with a new size IDN's gateway begins the file's next part by itself, as before |

### 5.3 As built
- **Where.** `crates/vesper-switcher/src/gateways.rs` (jobs, settings, status, disk checks) and `gateways/feed.rs` (what
  they are fed). The display has no gateways, no `Captures` and no recording flags any more. The trait is
  `Host::screen_pictures` with `Host::program_sound`; there is one way behind it, the lent one, with several programs
  and with `--one-process`. Today's way was not kept beside it: E3 had compared them already (§8).
- **The feed** works 100 ms behind the machine's clock, on a grid of the screen's frames counted from the instant all
  programs count from. Each tick gives the newest picture shown by then and the sound heard by then. Where sound is
  missing for 50 ms it gives silence, to the sample; a gateway gets no sound from before its own first picture.
  Transept's engine and its clock have no part in it.
- **Settings, API, status.** `machine/streaming.json` is the same file in the same form, read and written by the
  switcher; paths and answers are the same. While the switcher is away the status is empty and everything else answers
  503. Starting and stopping (a split and removing a target too) need the operator role and are audited as `screen.*`;
  the settings and targets are any paired client's (`access.rs`).
- **Its own crash.** The mark of §4.2. The recording goes on in a new file, the streams on new connections.
- **Transept switched off.** No engine and no GPU device: FFmpeg is looked at, which opens the GPU, only for an engine
  that runs, a recording or a stream, or when the settings are read (they name the encoders).
- **The end.** The switcher finishes its files before the display is told to stop; all files at once, 10 s at most.

### 5.4 Price
One more copy of each recorded screen. The switcher program runs on every machine. A switcher crash now ends screen
recordings for a moment; before, a display crash did.

## 6. Steps
Each can be released by itself. Lines are new or changed; moved lines are apart.

| # | Step | Lines, about | Risk | Proves |
|---|---|---|---|---|
| 0 | Experiments E1–E4 (§8; E1 and E2 done) | none in the product | – | that the plan can work |
| 1, built | "Keep connected" per camera: API, app, off by default | 100–200 | low | a camera so set survives the node's crash while not in use |
| 2, built | Still in control: everything through one trait, table of rights, gateway helpers shared, `render` makes a device on request | 500–800 | low to medium | the full list of what crosses |
| 3, built | Crate `vesper-switcher` | 200–400, + 16,900 moved | low to medium (merges with other work) | the compiler: no way to `Shared` |
| 4, built | `--role switcher`: remote host, kept facts, events, passing on with sockets, direct captions, stop order, status | 900–1,300 | **high** | **a stream and recording go on when control dies** |
| 5, built | Coming back after its own crash | 250–400 | medium | back on air without a hand |
| 6, built | The display's gateways | 600–900, + 1,600 moved | medium to high | one recording file through a display crash |

Notes:
- **Step 4 touches the starter.** The switcher stops before the desk and the display, because it takes from both. That
  is one more stopping step; finishing recordings may take up to 15 s (as the desk's), so the service's limit rises from
  65 to 80 s in both unit files, and the Windows service needs the same look.
- `--one-process` keeps working and is the way back if step 4 disappoints.
- No other large change to Transept's server code should run beside step 3.

## 7. Kill tests
Set-up: a camera source, a Vesper screen as an input, Vesper's sound and a desk bus; program and one camera recorded; a
stream to a local RTMP and a local SRT receiver; one app connected. A counter in the picture and a beep each second show
gaps and A/V offset.

| Kill | Must hold |
|---|---|
| control | no lost frame in file or stream; same connection; control answers again and the app shows the true state |
| display | one file, one connection; last screen picture, silence for its sound, both back by themselves |
| desk | one file; a crossfade, no click; bus back by itself |
| node | one file; every camera in use or set to "Keep connected" can still be cut to |
| switcher | screens, projector and desk untouched; after step 5 stream and a new file by themselves |
| control + switcher | starts from kept facts; streams back without control |
| node + switcher | stream and screens back; cameras follow when the node is back |
| display + control | as each alone |
| switcher three times in a row | the guard: no streams, a notice, no endless loop |
| switcher frozen, not dead | control answers with a clear error within its limit; the program ends itself when its engine hangs, as the display does (new work, in step 4), and is started again |
| the starter | all programs end and the service starts them again; after step 5 the stream comes back |
| orderly stop while live | files finished, no mark left, nothing goes live at the next start |

**Measured** (`tests/server/programs_switcher.rs`; Linux, Radeon 680M encoding, software rendering; 720p30, a camera and
a Vesper screen side by side on program, Vesper's sound, recording, live to a local RTMP and SRT server, an app
connected). "Without a picture" is the longest wait at each server; about 0.1 s is ordinary bursts.

| Ended | Back after | Without a picture: RTMP, SRT | Recording | Sound |
|---|---|---|---|---|
| control | 0.46–0.51 s | 0.08–0.11 s, 0.04–0.07 s | one file, no gap | no gap |
| display | 0.48–0.50 s | 0.11 s, 0.07 s | one file, no gap; the last slide stays | Vesper's silent 0.8 s |
| desk | 0.08 s | 0.11 s, 0.07 s | one file, no gap | silent 0.4 s until Transept's own mix takes over |
| node | 0.08 s | 0.09–0.11 s, 0.07–0.10 s | one file, no gap | no gap |
| switcher | 0.14 s | 1.0–1.5 s, 5.0 s | goes on in a second file | with the picture |
| switcher, control hanging | – | 4.9 s, 5.0 s | goes on in a second file | with the picture |
| switcher hanging (`SIGSTOP`) | 12–13 s | 13–19 s, 8–14 s | goes on in a second file | with the picture |
| the starter, then started again | – | on air 5.3 s after the start | goes on in a second file | with the picture |

With control, display, desk or node gone both servers keep the same connection. The API answers all along: within 50 ms
through a kill, within 2 s while the switcher hangs. After the fourth end in a row it starts without streams. Stopped in
order while on air (2.2 s), nothing goes live at the next start. The switcher has no helper processes on this machine.

**The recording and stream of a screen, measured** (`tests/server/programs_screens.rs`; same machine, software
rendering, Transept off; one screen recorded and live to a local RTMP server, the program sound playing):

| Ended | Back after | Without a picture: RTMP | Recording | Picture stands still | Sound silent |
|---|---|---|---|---|---|
| display | 0.47–0.48 s | 0.11 s, same connection | one file, no gap | 0.87–0.90 s | 0.84–0.85 s |
| control | 0.49 s | 0.11 s, same connection | one file, no gap | no | no |
| node, desk | 0.09 s | 0.11 s, same connection | one file, no gap | no | no |
| switcher | 1.0 s until both are on again | 1.3–1.4 s, a second connection | a second file; 1.2 s of the show in neither | – | – |

"No gap" is at most 34 ms between two pictures at 30 a second. After the fourth end in a row neither is started again,
and a notice says so. Stopped in order while on air: 1.5 s, with `--one-process` 1.0–1.1 s, files whole.

**Idle, Transept off** (debug build): 23 threads, 49 MB (17 MB its own), no GPU file open, 0.2 % of a core. Before step 6
the program ran there too, with 31 threads, 78 MB (36 MB its own) and the GPU open, as it looked at FFmpeg at each start.

**Not measured:** other pairs of programs at once, Windows, real cameras and platforms.

## 8. Experiments first
| | What | Decides | Stop if |
|---|---|---|---|
| E1 | A small program with the engine, one gateway, IDN cameras and a local RTMP receiver; `kill -9`, start again | time until picture on air and stream are back | over about 10 s, or it needs a hand |
| E2 | Display, drawer and a switcher with its own device, against today | video memory, late frames | late frames on a screen that has none today |
| E3 | A lent screen and sound recorded in another process, against today's gateway, also through a display kill | A/V offset (step 6 only) | offset over a frame, or drifting |
| E4 | Desk sound to a switcher in another process, at 24, 25 and 30 pictures a second, one hour | underruns, delay | clicks |

Known from earlier splits (measured): a killed same-machine source is back in 0.28–0.59 s; an IDN receiver takes
2.0–2.7 s to return after its sender crashed, up to 6 s at the same port; control's API is back in 0.47 s.

**E1, measured (2026-12-28, Radeon 680M, 1080p30, four IDN cameras on the same machine, killed five times with
`kill -9`): passed, with no hand.** From the program's start: first program picture 0.34–0.37 s, a camera on program
0.34–0.73 s, RTMP live 0.66–0.69 s. The RTMP receiver missed 0.93–0.95 s, the SRT receiver 7.4–7.5 s: it held the dead
connection, so the first try to reach it failed after 3 s and the second got through. All files, the killed ones too,
open and play to within a moment of the end. Time to notice the death and start the program is not in these numbers.

**E2, measured (same machine; a 1080p60 screen, a 1080p30 switcher that records with four cameras, a drawer that draws
in bursts; 30 s, twice each): passed.** No late frame on the screen either way (2,101 frames each; the slowest 1 % took
6.0–6.2 ms today, 5.2–6.3 ms split), none in the switcher (900 frames; worst gap 36–37 ms today, 37–40 ms split).

| Memory, all programs together | Today | Split |
|---|---|---|
| Video memory | 892 and 1,020 MiB | 908 and 908 MiB |
| Shared memory the GPU uses | 171 and 175 MiB | 239 and 242 MiB |
| Main memory | 378 and 382 MiB | 462 and 465 MiB |

So the split costs about 150 MiB in all: about 70 of memory the GPU shares and about 85 of main memory. The estimate in
§3 was right in size, but it is not video memory.

**E3, measured (2026-12-29, Radeon 680M, one 1080p30 screen drawn on the GPU, a flash and a beep at the same moment
every 2 s; 5 minutes, `kill -9` of the display, 40 s more; with no sound card and with ALSA's loopback card, twice
each): passed.** One show recorded three ways at once. Sound after picture in ms (below zero: before it), once settled,
before and after the kill; the second runs, with the code as it is now:

| | No card | Loopback card |
|---|---|---|
| As lent, before any encoder | +2, −16 | −10, −11 |
| Today's gateway (a new file after the kill) | +2.4, −16.0 | −10.3, −11.9 |
| Lent, recorded in another process | −1.6, −19.6 | −10.2, −13.4 |
| Transept's recording of the screen | +4.3, −13.9 | −1.3, −3.0 |

- A frame is 33.3 ms. Lent and today's stayed within it in all four runs, and nothing drifts: less than 0.1 ms over the
  5 minutes once settled. (Four runs of five minutes say nothing about hours.)
- Each play of the clip has its own offset of up to half a frame either way (the screen shows the nearest picture); all
  three ways share it. Transept adds up to half a frame of its own, as its frames fall between the screen's.
- The lent file is up to 4 ms off what was put into it; in the first run with no card it was a constant 16 ms (−24.0
  where today's had −8.0), with the gateway saying its sound was in place. Not explained.
- **Transept's recording can be over a frame off if it runs while the server starts.** Once, 2–7 s after the programs
  start, the engine's frame clock goes over from its own to the site's clock (its `clock_source` says so in the same
  moment, seen four times of four). That program frame is 37–56 ms long, the wait as long as its stamp says, but has the
  sound of 33 ms; the gateway makes up for the rest by 1 ms a second. The first run with no card began at −38 ms, was
  under a frame after about 8 s and settled after 20; the worst of the short runs on the software renderer had −47 ms.
  A recording begun after that is in place from its first flash.
- **A clock that is set** doesn't move Vesper's sound in Transept: a program frame's time comes from its timecode and
  the arrival of the least late frames, 32 ms after they began (30–32 ms measured at 25, 30, 50 and 60 pictures a
  second, up to 36 on the software renderer), never from the machine's clock. Unit tests step it by 20 ms to an hour,
  either way. With that, 3 minutes with no card: Transept +8.9 ms, +11.4 after the kill, no drift.
- **Pictures.** No gap over 33 ms in today's and the lent files (Transept's: 47 ms at most), none skipped by an encoder.
  At the kill the picture stands still for 0.8–1.8 s in the lent file and 0.6–1.6 s in Transept's, both going on in one
  file, silent; today's gateway dies with the display and begins a second file.
- Not measured: Windows, a real sound card or HDMI, real cameras, streams, 25, 50 and 60 pictures a second, screens with
  transparency or odd sizes, hours of it, and Vesper's sound by way of Cantor's desk, which still has no time on it.

The measurement is `crates/vesper-server/tests/server/lent_sync.rs`. Its recorder was test code then; since step 6 it
measures the product's own recording of the screen.

**E3 again, on the product's recording** (2026-12-29, the same set-up, 1080p30 drawn on the GPU). Sound after picture in
ms, before and after the kill:

| | No card, 5 min | Loopback card, 1 min |
|---|---|---|
| Recording of the screen | −3.5, −13.3 | +6.4, −19.1 |
| Transept's recording | +6.0, −4.1 | +28.3, +1.4 |

Within a frame in both, with no drift over the 5 minutes. After the kill the first flashes are up to 5 ms off where the
sound settles, within about 8 s. One file each; at most 33 ms between two pictures; the picture stands still for 0.8 s.

**The riskiest assumption:** after its own crash the switcher has its cameras and the stream back within a few seconds,
with no hand. The smallest test is E1; it needs no product code. If it fails, steps 1–4 are still worth it, since they
protect the stream from the other programs, and step 5 has to be thought again. Second is A/V sync over the lent sources
(E3), which can stop step 6 only.

## 9. Decided by the owner (2026-12-28)
1. **After its own crash the switcher goes live and records again by itself** if it was live within the last 5 minutes.
   The recording goes on in a second file, and a notice tells the operator.
2. **Keeping cameras connected is optional, never forced:** "Keep connected" per camera, off by default (§2.3).
3. **While the display restarts, stream viewers see the last slide,** its sound silent.
4. **Build now,** not after IDN's next release.

## 10. Not checked
- Windows, a separate graphics card, and machines with little memory: nothing here was tried on them.
- Real streaming platforms: how long they wait for a stream to return, and whether they accept the same key at once.
- How the IDN engine behaves when killed: known from its documentation only. The 10 s after which an unused input is let
  go is documented behaviour, not measured.
- What "Keep connected" costs with many 4K cameras.
- The starter's death ends every program, so also the stream, until the service starts again. This design accepts that:
  the starter does very little and is not expected to crash. On Windows that restart was not looked at.
- All line counts and the third device's memory are estimates.
