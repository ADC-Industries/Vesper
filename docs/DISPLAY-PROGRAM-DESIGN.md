# The display program: design
For `docs/PROGRAMS-PLAN.md`, step "display". **Steps 1–9 are built (§8.1, §8.4, §8.5); what is
unproven or open is in §8.6. Step 10 is later work.**
Sections 1–7 are the design as first written from reading the code, with what the built steps taught put in; their line
numbers are those of 2026-12-27 and have moved since. Numbers marked **target** are goals; measured ones are in §8.2.

Paths are under `crates/vesper-server/src/` unless they start with `crates/`; since step 5 most of them are in
`crates/vesper-show/src/` or `crates/vesper-display/src/`. "Control" and "display" are the two
programs. A **play** is one run of a video or audio item (it has an ID today, `show.rs:334`).

## 0. Decisions in short
1. **Cut at the show state.** Control decides what is live. Display gets the whole state plus the few documents that
   state refers to (the **bundle**), and does everything from there to the pixels and the sound, including opening and
   following videos.
2. **Playing moves to the display, deciding stays in control.** The actor's `sync_*` functions become a part of the
   display that compares "wanted plays" with "running plays".
3. **One clock for all programs**, so an `Instant` in the state means the same on both sides and after a restart.
4. **Thumbnails, exports, editor pictures and signage stills do not go to the display.** They get a renderer of their
   own (the **drawer**), which stays with control. This differs from the plan (§2.4).
5. **The switcher stays in control** until it is its own program, on control's own GPU device. Vesper's screens and
   program sound reach it as IDN same-machine sources.
6. **The display keeps its last state in a file** and comes back from it without control.
7. **Vesper's gateways (recording/streaming a screen) move with the display for now.** The plan's "recording goes on
   when display dies" is therefore *not* met until the switcher program exists.
8. **A projector on this machine goes black while the display restarts**, unless the last picture is held by someone
   else. Decided: hold the last picture where that is possible. A separate step (9, §6.3).

Steps 1–9 are about 5,400–8,700 new or changed lines (step 10, later, 1,100), plus about 12,000 lines moved between crates. The
largest risk is step 4 (decoupling the actor from the players), still inside one process.

## 1. What control and the renderer share today
### 1.1 How they talk
| Way | Where | Kind |
|---|---|---|
| Show state: a copy in a mutex, a version number, then `Cmd::Wake` | `lib.rs:861-865` `publish`, called from 12 places in `actor.rs` | **latency-critical**, one per change |
| Documents: `RwLock<Arc<ShowData>>` | `lib.rs:552`, swapped by the actor `actor.rs:1774-1862`, `1949-2027` | whole new `Arc`; read per frame by the engine |
| Render commands `Cmd` over an mpsc channel | `engine.rs:94-113` | wake: critical; the others: request/answer |
| Screen set-up `apply_config` | `engine.rs:463-582` | request/answer, seconds |
| Newest picture of a screen: `ScreenRuntime.latest` | written `engine.rs:2213`; read by `outputs.rs:700`, `preview.rs:145`, `gateways.rs:1238`, `lib.rs:385` (switcher) | **per frame**, 8 MB at 1080p |
| Running videos, audio, element plays: maps in `Shared` | `lib.rs:635`, `638`, `655` region | written by the actor, **read per frame** by the engine (`plan_contents`, `engine.rs:1242-1411`) |
| Sound hub: calls | `sound.rs:633-800` | calls from actor (15 places), element_video, live_sound, API |
| Program sound taps | `crates/audio/src/engine.rs` `TapBlock` | **every 10 ms**; captions, gateways, switcher sound, Cantor |
| Statistics, health | `ScreenStats` `engine.rs:141`, `Diagnostics` `lib.rs:1022-1250`, atomics | polled by the actor 1–4 times a second, `refresh_status` `actor.rs:2160` |
| `status_changed: Notify` | actor, `api/screens.rs`, engine | event |

There are no callbacks from the engine into the actor except `status_changed` and notices.

### 1.2 `Shared`, field by field (`lib.rs:551-693`)
**C** stays in control, **D** moves to display, **copy** control owns it and display holds a copy, **back** display
owns it and control keeps a copy for the API.

| Field | Goes | Note |
|---|---|---|
| `data` | copy (part) | display holds a small `ShowData` built from the bundle (§2.2) |
| `show`, `version` | copy | control owns; the bundle carries both |
| `screens` (`ScreenRuntime`, `lib.rs:485-542`) | D, back | `latest`, `outputs`, clock: D. `stats`, output states: back |
| `dev`, `config_lock` | D | development outputs; lock around `apply_config` |
| `diagnostics` | split | screens/outputs/render part: D, back. The rest: C |
| `adapter`, `render_caches`, `decoder` | D, back | the drawer has its own; the API names both |
| `fonts`, `fonts_generation` | C | from the drawer's renderer, same font files, so the same list |
| `library_fonts` | copy | font files by path in the bundle; each renderer loads them |
| `fonts_missing_memo`, `print_fonts`, `slide_exports`, `measurer`, `font_options` | C | `font_options` also given to display at start |
| `wake` | D | control's version becomes "send the bundle" |
| `videos`, `audios`, `element_plays`, `live_sound` | D | 5 modules write or read them today (§1.3) |
| `video_thumbs`, `video_durations` | C | FFmpeg stills for the media list, no renderer involved |
| `sound` | D, back | levels go *into* the state (today only in memory, `actor.rs:1414-1452`) |
| `live_sources` | D, back | list of sources and small pictures: back |
| `displays` | D, back | list: back; identify: a command |
| `step_groups` | D | |
| `captions` | D, back | its sound is there (`captions.rs:1072-1101`) |
| `gateways` | switcher | (in D until 2026-12-29) |
| `signage` | split | store, API, feeds, weather: C. schedule, compose, plan: D |
| `transept`, `transept_video`, `transept_streams`, `transept_sound` | C | until the switcher program; new inputs (§4) |
| `cantor` | C / desk program | gets sound over IDN (§5) |
| `events`, `recent_notices`, `announced`, `status_changed` | C | display's notices arrive as events |
| `codex*`, `uploads`, `library`, `mirror`, `search`, `backups`, `exports`, `cloud_restore`, `adopt` | C | |
| `auth`, `site`, `presence`, `ccli`, `last_used`, `cues`, `updates`, `releases`, `mosaic`, `translate`, `idn_doctor`, `launcher_api`, `mdns_on`, `listening`, `started` | C | |

### 1.3 Direct calls that must be cut
| Caller in control | What it does | Becomes |
|---|---|---|
| `actor.rs:1021-1145` `sync_videos` | opens decoders, waits up to 400 ms for the first frame (`playback.rs:47`), sets the transition's start (`:1130`), clears the play on failure | display's player follower; result as an event |
| `actor.rs:1161`, `1188`, `1203`, `1215`, `1289-1411` | retire videos; element sound; live sound; audio inputs; audio layer | same |
| `actor.rs:1455-1620` | play/pause/seek/loop, reads the position *now* | command with an ID; result comes back (§2.3) |
| `actor.rs:773-791` | "previous" restarts the track if it is past 3 s | control's extrapolated position is good enough |
| `actor.rs:1623-1703` `media_tick`, 4/s | end of video clears the layer or marks it; end of audio starts the next | event `ended` / `advanced` |
| `actor.rs:2281-2583` `build` | positions, stats, health for the apps | reads the copies |
| `actor.rs:1774-1862` `configure` | checks against `displays.list()`, then `apply_config` | checks against the copy; apply as a command with an answer |
| `actor.rs:367` | macro starts/stops a recording | command with an answer |
| `thumbs.rs:348,432`, `exports/mod.rs:224`, `mosaic/slideshow.rs:372` | pictures through the render thread | drawer |
| `api/screens.rs:350` | identify a display | command, all inside display |
| `api/signage.rs:114`, `signage/mod.rs:1676,1691` | wake the renderer | display's own, or a new bundle |
| `api/streaming.rs` (13), `api/captions.rs` (6), `api/sources.rs` (2), `api/details.rs`, `api/machine.rs` | reads and commands | copies and request/answer |
| `transept/library.rs:858` | a Vesper screen as a switcher input | IDN source |
| `lib.rs:1964-1967` | tap for Cantor | IDN source |

**Latency-critical:** a click (state → picture) and the pictures and sound themselves. The latter never leave the
display except through IDN. Everything else is request/answer or a few times a second.

## 2. The cut
### 2.1 Where to cut: four ways compared
| | A. Display reads the data folder itself | B. Control sends finished screen plans | C. State + bundle (**picked**) | D. Only outputs apart |
|---|---|---|---|---|
| Crosses | show state only | every plan, for each screen | state + referenced documents | every picture, shared memory |
| Without control | goes on | clocks, timers, stage and signage **stop** | goes on | last picture only |
| Order | click can overtake the file change it refers to | fine | fine: one message holds both | fine |
| Memory | whole library twice | small | small | frames ×2 |
| Library | the IDN library has one opener: control | not needed | paths resolved by control | not needed |
| Render crash | recovers | recovers | recovers | **still kills control** |

- A fails on order and on the library.
- B fails the plan's first rule, since `plan_screen`/`plan_stage` read timers, clocks and conditions on every frame
  (`show.rs:2740-3095`, `live.rs:140-196`).
- D does not protect control from the renderer, FFmpeg or the GPU driver, which is what the split is for. It does
  solve "black while restarting", so the seam it needs (`FrameSource`, `outputs.rs:688`, already a trait) must stay
  clean. §6.3 gets most of the same with much less.

### 2.2 Control → display, stream 1: the bundle (whole states)
One message per change, on one ordered connection. Newer replaces older in the sender's queue; nothing is ever merged.

```text
DisplayState {
  run, seq,                 // run = the starter's run ID, seq = control's version
  show: ShowState,          // as today, times on the shared clock (§2.5)
  cursor: Option<LiveSlide>,// computed by control
  next:   Option<LiveSlide>,
  levels, inputs_on,        // sound levels and mutes, now part of the state
  transports: {play → {base, at, rate, paused, looping}},
  audio_queue: [..],        // what follows by itself, one round, already shuffled
  docs: {key → hash},       // the documents this state refers to
  control_only: opaque,     // position, cleared, pending, overrides: kept for control (§6.2)
}
Doc { hash, body }          // sent before the first state that names it, once per connection
```

**Which documents:**
- the live, announcement, position and next presentations, and any slide held (`detached`);
- playlist rows around the cursor, looks, masks, the themes in use, props, messages, stage layouts, timers, clock
  format, macros' names shown on stage;
- media assets in use **with their resolved absolute path**, font files, video inputs and bindings, audio inputs and
  routing;
- screens, outputs, audio device, caption settings;
- signage: `signage.json`, feed and weather rows, and the presentations it uses.

**Why `cursor` is sent:** `ShowState::cursor` (`show.rs:2544`, also used at `stage.rs:541`, `live.rs:167`) walks the
playlist. On a part of the data it would find a wrong or no next slide without any error. All functions of this kind
must be found and either sent or proven local. That is what the shadow check in step 3 is for.

**How display uses it:** it builds a `ShowData` (`crates/vesper-codex/src/data.rs:181-216`) holding only these
documents, with `MediaLibrary::detached()` (`library.rs:460`) and a new table of resolved paths that `asset_path`
(`data.rs:1217`) asks first. `plan_screen`, `plan_stage`, `live_context` and `sounding` run unchanged. This is the
point of the design: the drawing code is not touched.

**Size and speed:** a click changes `show` only: a few KB. Documents are sent **ahead**, when a presentation becomes
the position or the next item, so they are there before the click. A click on something never announced sends the
document in the same write; one song is tens of KB.

**Media-only changes** must keep today's rule that they swap data without a new generation (`actor.rs:1949-2027`), or
every import would redraw and re-plan the screens.

### 2.3 Control → display, stream 2: commands
Never dropped, in order, each with an ID, each answered. On the *same* connection as the states, so "seek" can't
overtake the "play" it belongs to.

- transport: play, pause, seek, restart, loop, on a play ID;
- `apply_config` (answer: per screen/output, what failed), identify a display, sound test;
- captions: line, clear; gateways: start, stop, settings;
- recapture a source, sources' small pictures wanted (with an end time);
- `stop` (orderly).

Transport results are kept in the state (`transports`), so a restart restores a paused video as paused. Levels are
*state*, not commands: a fader sends a new state, latest wins.

Request/answer that isn't time-critical (preview pictures, details, logs) uses ordinary calls through
`vesper_programs::local::Client` on other connections, so a slow one can't hold up a click.

### 2.4 Thumbnails and exports: another cut than the plan's
The plan puts them in the display. Today they share the render thread: live screens first, then one job (`engine.rs`
render loop, about 940–1125). A `ThumbJob` is already self-contained (`engine.rs:116-137`).

**Recommendation: a drawer with its own renderer and thread, outside the display.**

For:
- An odd font, a huge picture or a driver fault in some library slide can't black out the service. Thumbnails touch
  *every* document; the live screens only what was chosen.
- No large data crosses between control and display (an export is hundreds of pictures).
- Editing and browsing work while the display is down, and the display bundle stays small.
- Control needs a GPU device anyway while the switcher lives there (§4).

Against:
- a second font set and decode cache: under 10 MB, measured (§8.2; as a process of its own with its own device, more);
- live frames lose their strict priority over thumbnails: they now compete in the GPU driver, so it
  has to be paced (§8.1).
- until the drawer is its own process, a driver fault in a thumbnail takes control down (screens go on, apps
  reconnect). That is the reason for step 10.

First it is a thread in today's process, sharing the one device (`crates/render/src/lib.rs:84-106` allows many
renderers per process on one device). That adds no new way to crash and proves the cut. A
process of its own ("draw") can follow at any time, as nothing but `ThumbJob` crosses.

**Live previews** are different: they show what the display really shows, so JPEGs are made in the display from
`latest` (`preview.rs`) and go to control over a local connection. That is tens of KB each, a few per second. This is
a picture on the private connection, against the plan's wording ("pictures never go this way"); this is the one
exception, as an IDN source per preview costs far more.

### 2.5 Time
`Instant`s are all over the state: `LayerChange.at` (`show.rs:266`), `BuildState.at` (`:286`), `PendingAction.due`
(`:163`), `StageMessage.shown_at`, timers' `since` (`timers.rs:108`). Two ways:

- Send ages ("0.31 s ago"): simple, but every message carries a transit error, and transitions, build steps and sound
  would each jump by a different millisecond.
- **Send the machine's monotonic clock (picked).** `Instant` is `CLOCK_MONOTONIC` on Linux and the performance counter
  on Windows, both the same for every process. Each program takes one pair (Instant, clock value) at start and
  converts with it. Error: under a microsecond. Doesn't survive a reboot, which the run ID covers.

`audio::epoch()` (`crates/audio/src/lib.rs:76`) is "the first call in this process" today. All timecodes and the frame
grid hang on it (`engine.rs:305-367`, `gateways.rs:1153`). It must become a value handed out by the **starter**, so
pictures, sound and recordings stay on one grid across programs and restarts.

`PLAY_ID` and `CHANGE_SEQ` count from 1 in each process (`show.rs:333-334`). After a restart of control the numbers
would repeat and the display would take a new video for the old one. They must start above everything used before
(restart count in the high bits).

### 2.6 Display → control: events
| Event | When | Used for |
|---|---|---|
| `opened(play, at, duration)` / `failed(play, why)` | once per play | transition start, notice, `play = None` |
| `anchor(play, clock, media time, rate, paused)` | on every change, and each second | control extrapolates the position; no 4/s polling |
| `ended(play)` | once | control clears the layer or marks it ended |
| `advanced(play, item)` | audio layer went on by itself | control follows |
| `status` (whole): screens' statistics, late ticks/renders, outputs, displays, sound, inputs, sources, captions, gateways | on change, at most 4/s | `build`, notices, API |
| `meters` | 10/s, latest wins | apps |
| `caption(line)` | per final line | switcher's captions, transcripts |
| `notice(level, text, key)` | as they come | notices |

Status is a whole state too, so a control that comes back needs no history.

### 2.7 Decisions that depend on playing
First, a correction: **the end of a video does not go to the next slide today.** It clears the layer or marks it ended
(`actor.rs:1623-1703`). Only the audio playlist advances. So:

- **Video end:** what the *screen* does at the end (hold, loop, clear) is already applied by the renderer, exact to
  the frame (`playback.rs`, `view()`). Control only follows with the document side. If the event comes late, or twice
  after a reconnect, nothing visible changes, because events name a play and an old play is ignored.
- **Audio playlist:** the display must not wait for control. The state carries what comes next; the display starts it
  and says `advanced`. Items that fail are skipped in the display (as `sync_audio` does today). If control changed the
  queue meanwhile, control's newer state wins.
- **Conditions** on media state (`engine.rs` `live_context`, about 2540–2600) and countdowns to a video's end are
  evaluated in the display as now.
- **Timers:** both sides compute the same value from the same start and clock. `timer_tick` (`actor.rs:2031`) only
  reports to the apps, except that an expired timer re-checks element sounds: that check moves to the display.
- **Delayed actions** (`pending`) stay in control and stand still without it. On return, those overdue by less than
  5 s run, older ones are dropped with a notice (decided). A macro firing a minute late in a service is worse than one
  that didn't.
- **"Next slide when the video ends"**, if ever wanted, belongs in control and costs one event trip (about a
  millisecond).

### 2.8 A click, step by step
Today: command → actor `apply` → `settle` (opens a video if needed) → `publish` → `Wake` → next tick of the screen's
clock. New: … → `publish` = serialize and write → display parses, fetches nothing → `Wake`.

- **Target: at most 2 ms more at the 99th percentile**, against a frame of 16–33 ms. JSON for a few KB is enough;
  `docs` bodies are only parsed when new. Binary is a later optimisation if E2 asks for it.
- A click on a video gets **better** for everyone else: today the actor itself waits up to 400 ms for the first frame,
  holding all other commands. In the new cut only that layer waits: the display holds the previous picture and starts
  the transition when the video can show frames, as now.
- Not HTTP per click: one open stream (`Client::open`), with the sender in its own task so the actor never blocks on
  the socket.

## 3. Files and the Codex
- Control resolves every asset to an absolute path, as today (`data.rs:1217`, `library.rs:544`). The display only
  opens files, read-only. It has no library, no index and no cloud account.
- **IDN library files must not disappear under it.** Control marks items in documents so they can't be deleted, but a
  cache could drop a file while control is up, or move it. An open file goes on playing on Linux. On Windows an open
  file may instead block the move or deletion; to be tried.
- A file that isn't there yet (cloud): control sends the asset as "not here", the display draws what it draws today
  for a missing file, and a new state follows when it arrives.
- With control gone the display has: the live items, the next ones sent ahead, the audio queue, and all signage. It
  can't show anything else, and nobody could ask for it.
- Fonts: paths in the bundle. The renderer already takes a font set by change (`lib.rs:1511-1520`).

## 4. GPU devices and the switcher
The rule "one device per process" (`crates/render/src/lib.rs:84-106`) comes from a race in the Vulkan loader *within*
a process. Two processes with one device each don't touch it.

Today the switcher composites on the renderer's device: `process_device()` (`render/src/lib.rs:143`), used at
`lib.rs:727`. That function never *makes* a device. After the split control has no renderer for screens, so either the
drawer has made one, or none exists and the switcher falls to `gpu: None` or makes its own, which would be a second
device in the process.

**Until the switcher is its own program:**
1. The drawer's renderer is made at control's start, before the switcher. `process_device()` then works unchanged.
   Nothing new is needed in `render`.
2. If the drawer later becomes its own process, `render` gets a public "make the process's device".
3. FFmpeg's probe stays before the renderer in both programs (`lib.rs:1660-1662`), and `vulkan_encode_off` stays first
   in `main` for every role (`main.rs:262`).
4. **A Vesper screen as an input** (`transept/library.rs:848-900`): today it polls `latest` in memory and converts
   RGBA. New: the display publishes such a screen as a private IDN source while control asks for it, and the switcher
   adds it as an ordinary IDN input with `keep_active`.

**Cost:** video memory for a second device (the drawer's anyway); GPU time shared between processes without
priorities, so a heavy switcher picture can make a screen late (E3); and about one frame more between a Vesper screen
and the switcher's program. That frame stays when the switcher is its own program.

**Splitting the switcher first** would avoid doing points 1 and 4 twice, but its sound from the desk needs a later IDN
release (the plan). Keep the plan's order.

## 5. Vesper's program sound
Today the engine thread mixes a 10 ms block and gives it to taps at mix time, stamped with the time it will be heard
(`TapBlock.heard_at`). Cantor feeds it at once (`cantor/mod.rs:1605-1645`).

- **Made in the display**, by one more tap of the master bus, in its own thread next to the outputs. One private
  same-machine IDN source with a fixed name that isn't shown to people. 48 kHz, the bus's channels, 10 ms blocks.
- **Sent at mix time, not at `heard_at`.** Otherwise the desk would get it later by the whole sound card latency.
- **Two takers:** the desk (or Cantor in control until then) and `transept_sound`. Captions and gateways use the tap
  directly, as they are in the display.
- **Clocks:** the mixing thread is paced by the machine's clock, not by the card. So the source runs at the machine's
  48 kHz. The desk's card runs at its own; IDN's input corrects the drift there, as for any network source. The two
  sound cards never need to agree. The timecode uses the shared epoch, so the switcher can align sound with a screen's
  picture.
- **Delay:** the desk was measured with an in-process feed against an IDN source from another process:
  medians within half a millisecond of each other (for example 23.8 against 23.3 ms on a busy machine, no breaks). The
  plan allows 30 ms more than today.
- **At a restart of the display** the desk hears silence, keeps the channel, and reconnects. The gap must be faded,
  not clicked; to be heard in the kill test.
- **Without a desk**, Vesper's own sound card is opened by the display directly. Nothing changes.

## 6. Restarts
### 6.1 The display dies in the middle of a video
The display writes `display/last.json` (the bundle's state, its documents beside it by hash) in the starter's run
folder: after each state, at most 4 times a second, on its own thread, replace-by-rename. Anchors go in once a second.
The run ID says whether it is still this machine run; after a full service start it is ignored and Vesper starts
blank, as today.

| Order | What | Target after the kill |
|---|---|---|
| 1 | starter notices, starts it at once | 0.05 s |
| 2 | FFmpeg probe, GPU device, shaders, fonts | 1.0 s |
| 3 | state read from the file (or from control, the newer wins) | 1.0 s |
| 4 | outputs open under the same names; first picture is the **real** one, slides and images included | 1.5 s |
| 5 | sound card open, program sound source back | 1.5 s |
| 6 | videos opened at their place | 2.5 s |
| 7 | network inputs back | 3 s |

- **No black first frame:** outputs are opened only when the first real picture is drawn. A receiver that still holds
  its last picture then goes straight to the right one.
- **A video's place:** last anchor + time since, on the shared clock; for a loop, modulo its length; past the end,
  what its end behaviour says. So it is where it *would have been*, still in step with timers and countdowns. The
  player can open at a position (`crates/media`, `Player::open`, `start`). Paused stays paused at its place.
- **No transitions are replayed**, builds are shown at their end, stage flashes are not repeated.
- **Crash loops:** if it dies again within 10 s of showing a state, the next start leaves out the plays of that state
  (still slides stay); after a third time, it starts with only the screens' backgrounds and says so in a notice.
  Otherwise one broken video keeps all screens dark for the whole service.

Measured (E1, §8.2): rows 1 to 4 and 6 together take about 0.4 s on this machine. What a network receiver sees is longer.

### 6.2 Control dies
| Goes on in the display | Stands still |
|---|---|
| screens, transitions under way, timed builds | clicks, remote control, apps |
| videos and loops, all sound, the audio queue | macros, delayed actions |
| clocks, timers, countdowns, stage flash | editing, imports |
| signage: schedules, playlists, overrides ending | signage feeds and weather (last rows; weather hides itself after 6 h) |
| captions (whisper is its own process) | captions to the switcher |
| outputs, hot-plugged displays, step groups | screen set-up |
| recording and streaming of a screen | starting or stopping one |
| network inputs already in use | finding a new input by name |

- **Inputs must be held.** `live_sources` closes a receiver after 5 s unused (`live_sources.rs:45`), and the plan
  notes that new connections by name fail while control or the node is away. So every source used by the live items,
  the sent-ahead items and signage is held open, by the state, not by use.
- **When control comes back** it asks the display for its last state *before* it answers any app. If the run ID is the
  same, it takes `show` and `control_only` as its own and continues with a higher `seq`. The display sees the same
  state and changes nothing. Documents changed on disk meanwhile then arrive as a normal change.
- If both died, control takes the display's file, by the same path.
- A control that finds **no** display starts as today; it never waits for it with its API.

### 6.3 The picture while the display is away
- **Network outputs:** the source vanishes. Many receivers hold the last picture for some seconds, some go black.
  That's theirs to decide.
- **Projectors on Linux:** the display's file closes, the kernel removes its framebuffers, and the output goes off
  (`crates/displays/src/lib.rs:1682`). Many projectors then search for a signal for several seconds, perhaps longer
  than the restart itself. **Proposal:** the starter holds a duplicate of the opened graphics device. As long as
  one holder is left, the last framebuffer should stay on screen. The new display gets it back and takes over with its
  first picture. This follows from how the kernel ties framebuffers to the open file; **not tried yet**.
- **Windows, and Linux with a desktop:** the window goes and people see the desktop. A small black cover window behind
  it, held by the starter or a helper, gives black instead. The last picture isn't possible that way without a copy
  per frame.

**Decided:** hold the last picture where possible (Linux); black elsewhere.

### 6.4 Both sides' connection
The display serves, control connects (as desk and node). On connect the display says its version, run ID and the
hashes it has; control sends the state and missing documents. Different versions refuse each other (same package, so
only while an update runs). A break without a death reconnects at once and costs nothing visible.

## 7. Tests
About 100 uses of `server.shared.…` in `crates/vesper-server/tests/server/` reach something that moves:

| Module | Uses | What it touches |
|---|---|---|
| `audio` | 32 | sound hub, element plays, state, videos |
| `media_live` | 12 | videos, audios, screens, state |
| `video` | 7 | screens, videos, state |
| `live_sources` | 6 | receivers |
| `signage` | 6 | element plays |
| `live_sound` | 5 | live sound, sound, screens |
| `audio_inputs`, `images`, `screens_in_step` | 3 each | sound; decoder, screens; step groups |
| `builds`, `masks`, `stage`, `screen_adjust`, `screen_config` (2 each), `chords`, `live_data`, `looks`, `soak` (1 each) | 14 | screens |
| `transept` / `transept_video` | 5 / 7 | the screen-as-input path changes |

`captions`, `exports`, `streaming` and `displays` use the API only and need no change. Nearly all picture tests go
through `common::latest` and `wait_frame` (`common/mod.rs:742,748`).

- **By default a test runs the display role inside the test's process**, but over the real connection with real
  serialization. `RunningServer` gets `.display` next to `.shared`; the edits are `.shared.X` → `.display.X`. Every
  test then checks the protocol for free.
- **New module `display_program`:** real processes (the pattern of the node's `programs.rs`): kill the display with a
  video, sound, a recording and an app connected; kill control; kill both; crash loop; a hang (`SIGSTOP`) is noticed.
- Fake displays come in through `ServerConfig` today; a separate process needs a flag for them.
- The soak run gets the display's own numbers and one kill per simulated Sunday.

## 8. Steps
Each leaves a server that works and can be released. "Lines" are new or changed ones; moves apart.

| # | Step | Lines | Risk | Proves |
|---|---|---|---|---|
| 0 | **Done** (§8.2). Experiments E1–E3; no product code | – | – | whether targets and the drawer hold |
| 1 | **Done.** Shared clock, epoch given from outside, play IDs and change numbers that don't repeat, levels and transports into the state | 300–500 | low | state can be written down and read back: a test saves, loads and compares |
| 2 | **Done.** Drawer: thumbnails, editor pictures, exports, slideshow stills on their own renderer and thread | 400–600 | low–medium | live frames no longer wait for a thumbnail; late frames under a thumbnail load, before/after |
| 3 | **Done.** Bundle: type, builder, partial `ShowData`, path table. A **shadow check** in debug and tests: plan every screen from full data *and* from the bundle, compare fingerprints | 1,000–1,500 | medium | the bundle is complete, over all existing tests |
| 4 | **Done** (§8.4). Player follower and events; actor no longer touches players, sound or `ScreenRuntime`. Still one process, plain channels | 1,500–2,500 | **high** | A/V tests, clicks during video opening, ends, seek, playlists |
| 5 | **Done.** Crate `vesper-display`; planning code both sides need goes to a shared crate | 300–600, ~12,000 moved | medium (merges) | nothing in the display can reach `Shared`: the compiler says so |
| 6 | **Done.** The connection: serialize, one ordered stream, status back; default in tests | 600–900 | medium | click-to-frame within 2 ms of step 5 |
| 7 | **Done** (§8.5). Program sound and wanted screens as IDN sources; switcher and Cantor use them | 400–600 | medium | delay ≤ 30 ms, no clicks over an hour |
| 8 | **Done** (§8.5). Role `display`: own process, last state in a file, coming back, crash-loop guard, held inputs, notices, stop order | 700–1,000 | **high** | the kill tests, Linux and Windows |
| 9 | **Built, not tried on a projector** (§8.5). Picture held over a restart (§6.3) | 200–500 | medium (hardware) | a real projector keeps its signal |
| 10 | Later: drawer as own process; gateways to the switcher | 300 + 800 | medium | recording survives a display crash |

- Moved in step 5: `engine`, `outputs`, `playback`, `sound`, `live_sound`, `element_video`, `live_sources`,
  `captions`, `audio_inputs`, `preview`, `gateways`, `displays` (12,304 lines) and part of `signage`. Needed by both
  sides: `show` (state and planning), `stage`, `live`, `timers` (6,114 lines).

### 8.1 What steps 1–3 made
Everything is still one process and nothing a user sees changed.

**Step 1, clock and state.**
- `crates/vesper-clock`: an `Instant` as nanoseconds of the machine's monotonic clock and back, with serde forms.
  Counters that must not repeat after a restart (`PLAY_ID`, `CHANGE_SEQ`, the content generation, the state's version)
  start at that clock's microseconds: no restart count to hand around, and below 2^53 for the apps.
- The starter makes the timeline's zero point once and sends it in every program's `Hello`; `audio::set_epoch` takes it
  before anything asks for `audio::epoch()`.
- `ShowState` can be written and read back equal. `ShowState::playout` (`src/playout.rs`) holds the sound levels and, per
  play, the transport: where it was, when, its rate, paused, looping, length. The actor writes it in whenever a play
  really moved off that line (more than 20 ms), without waking the renderer.

**Step 2, drawer** (`src/drawer.rs`). Its own renderer and thread on the process's one device, made at the first job. The
live render thread says when a pass begins, ends and when the next is due; while something moves, a job starts only when
the gap is long enough for what jobs of its size took lately. After 300 ms without such a gap it goes right after a pass,
so thumbnails never stop. GPU errors of a job stay with the drawer (`render::keep_own_errors`).

**Step 3, bundle** (`src/bundle.rs`) and **shadow check** (`src/shadow.rs`, `ServerConfig::shadow_check`; on in debug builds
and tests, off in release builds). Each time the screens are planned anew, another thread takes the bundle through JSON,
plans every screen and stage from it and compares fingerprints and what conditions read. A difference counts
if it is there twice in a row. A server that found one panics when it stops, so any test that meets one fails. All server
tests pass with it, and a random walk of 4,000 states over a made-up show. That it notices was tried by leaving things
out of the bundle on purpose (settings, themes, playlists, next slide, paths, timers): each made tests fail.

What a bundle must hold beyond §2.2:

| Needed | Without it |
|---|---|
| the show settings | licence line, default fade and canvas size wrong |
| the whole playlist, not rows around the cursor | headers and "next item" wrong |
| playlist rows with their names filled in | rows are named after songs and media that aren't sent |
| the playlists of the live slide, of the position and of the next slide (up to three) | wrong "next" when an announcement was triggered from elsewhere |
| themes by `template_origin` of slides and presentations | second-language text unstyled |
| the cursor (`ShowState::sent`) | `next` steps over presentations that aren't there, without an error |
| the content generation | every fingerprint differs |
| what the signage channels use | they play whatever is live |

### 8.2 Measured
Linux, 16 hardware threads, one built-in GPU (Radeon 680M), release builds, load 2–5, made-up show. Not measured: a separate GPU,
Windows, a projector, a receiver on another machine.

**E3, late frames.** 1080p screens with a slide over a looping 1080p60 video, IDN outputs without a receiver, thumbnails asked
for one after the other without a pause. 20 to 45 s a run; the
numbers are counts in that time, not scaled.

| Screens | Thumbnails | Late frames | Thumbnails/s | Video memory + GTT, MB | Resident memory, MB |
|---|---|---|---|---|---|
| 1 at 60 | none | 1 in 45 s, 1 in 20 s (and once, before the drawer, 116 in 45 s at load 4–7; not explained) | – | 184 + 79 | 294 |
| | on the render thread, before | 0 in 45 s, 0 in 20 s | 102–106 | 184 + 79–83 | 365 |
| | drawer | 0 in 45 s, 2 in 30 s | 59–61 | 184 + 79 | 358–361 |
| 2 at 30 | none | 0 in 45 s | – | 184 + 82 | not read |
| | on the render thread, before | 0 in 45 s, twice | 131–201 | 184 + 82 | 418 |
| | drawer | 0 in 45 s, 0 in 30 s | 100–201 | 184 + 82 | 426–427 |
| 2 at 60 | none | nearly all (about 54 pictures a second) | – | 184 + 82–85 | 337–343 |
| | on the render thread, before | the same | **0** (requests time out after 30 s) | 184 + 82 | 344 |
| | drawer | the same | 3.2 | 184 + 85 | 331 |

- The drawer costs the screens nothing measurable, and next to no memory. (Without pacing the experiment had 1,176 late frames a
  minute with one screen at 60, and 256 MB more video memory; the drawer's small caches avoid the latter.)
- Beside a 60 fps screen it is slower, about 60 a second instead of 105: one job per gap. At 30 fps it is as fast as before.
- Two 1080p60 screens with a video are more than this GPU holds, with or without thumbnails. There thumbnails used to stop
  altogether; now they come at about three a second.

**E1, from `kill -9` to the picture.** One 1080p60 screen, 200 songs, 10 rounds, warm disk cache, whole server in one process with
its IDN Node. Median (range) in ms since the kill:

| Step reached | Slide asked for again through the API | State kept in a file |
|---|---|---|
| process runs (`main`) | 35 (32–37) | 33 (28–36) |
| FFmpeg probed (about 84), IDN Node open (about 4) | 124 (112–128) | 125 (113–134) |
| documents read | 221 (209–233) | 222 (206–241) |
| GPU device | 254 (243–268) | 256 (237–274) |
| fonts, renderer ready | 258 (247–272) | 260 (241–278) |
| video open at its place | – | 386 (362–695) |
| outputs open | 261 (250–275) | 389 (367–698) |
| **first correct picture made** | **327 (322–340)** | **418 (394–729)** |
| receiver: the name is back | 371 (295–388) | 501 (391–771) |
| receiver: says the source is lost | 1,216 (1,160–1,372) | 1,186 (1,115–1,315) |
| receiver: connected again | 2,332 (2,276–2,487) | 2,300 (2,233–2,430) |
| **receiver: first picture, already the right one** | **2,363 (2,297–2,503)** | **2,331 (2,268–2,443)** |

- **The program itself is far below the 1.5 s target**: 0.33 to 0.42 s, with no black or wrong picture first. FFmpeg's
  probe, GPU device and fonts, feared to take a second, take about 120 ms together (84, 30, 4). To start, the display program needs neither the Node nor the library and its
  documents, about 100 ms of this; opening the video takes about 125 ms.
- **What an IDN receiver sees is not**: about 2.3 s. It reports the source lost only after about 1.2 s, though the name is
  back by then, and connects again about 1.1 s after that. No start-up work changes this. It is the receiver's
  behaviour in the library; to be taken up with its maintainers (steps: kill a sender, start it again under the same name on the
  same machine within 0.5 s; seen: 1.2 s to `Lost`, 2.3 s to `Connected`; wished: notice the new sender by its announcement).
- With the state kept, the video came back where it would have been (median 4 frames behind, worst 20).
- A cold disk cache, a busy machine and a first start after an update (shaders) are slower and not measured.

**E2, state over a socket** (release build): the state alone 0.013 ms at the median, with every document it refers to 0.293 ms,
99th percentile 0.030 and 0.659. The 2 ms target holds. Not measured: messages with pauses between them, Windows.

### 8.3 Notes for steps 7 to 9, as they were before them
- **Step 7.** `display::InProcess` is the whole of what control still takes from the display in memory: the program sound's
  tap (desk, switcher), a screen's newest frame (switcher) and the gate that keeps the drawer out of the render thread's
  way. The first two become IDN sources. The gate has no counterpart between processes: give the drawer's jobs a fixed
  pace, or send the passes' times over the connection and measure E3 again.
- **Step 7 or 8, `--role display`.** `Display::start` and `Display::serve(place, key)` are all the new program needs;
  control's side is `display_link::connect(client)`, which already connects again for good. `lib.rs` has the one place
  where the two are put together. The display owns two settings files, the captions' and the recording's; both must
  stay readable by settings backups.
- **Step 8, after a restart of the display.** A new connection gets every document, the state, fonts, discovery server and
  signage programme again. Not yet told anew: that a play failed meanwhile (the display tries it again and says so) and
  that one opened meanwhile (its transition then counts from the trigger). A signage item's start time is each side's
  own; both agree within a tick while they run, but a display that starts anew starts the item anew.
- **Step 8, after a restart of control.** The numbers of the states start at 1 in every control process. The display takes
  them as they come and forgets what an earlier control waited for, so nothing breaks, but the plays of the kept state must
  carry their old IDs (they do: `ShowState` is what is kept).
- **Step 8.** Delayed actions, the audio playlist's next track and what follows a video's end are control's: while control is
  away nothing comes next.
- **Step 8, coming back to network receivers.** From the IDN maintainers (read in their code, not measured): after `Lost` a
  receiver waits a fixed 1 s before it looks the name up again, but for 10 s after a loss it also tries the last address
  every 250 ms. That helps only if the sender is back on the same address **and port**. So keep each output's port in the
  last-state file and ask for the same one after a restart (any free one if it is taken), use the restart notice for
  planned restarts, and measure E1 again. Two changes on their side are queued, without a release named: connecting on the new
  announcement, and noticing a dead sender sooner. Whether the public API has an option for the port is still to be looked up.
- **Step 8, the first pictures after a start.** On a real GPU under heavy load, about 1 in 2,000 freshly started programs gets one
  wrong frame (empty, black, or the one before) among its first five; never seen in a long run (1.02 million frames) nor
  with the software renderer, and the code before these steps does it too. The display program should draw a few
  throwaway frames after its start, before the first picture goes to an output. Whether that cures it is untested: measure it then.
- **Step 9** and the receivers' reconnecting decide what the audience sees, not the start-up time. The seam it needs
  (`FrameSource` in `outputs`) is untouched.

### 8.4 What steps 4–6 made
Still one process, but the display side is spoken with only over a connection, in the product and in every test. Nothing a
user sees or hears was meant to change.

**Crates.** `vesper-show` (state, planning, bundle, shadow check, the words of the connection) ← `vesper-display` (players,
sound, screens, outputs, captions, recording, live sources) ← `vesper-server` (control). The display can't name `Shared`.

**The connection** (`vesper_show::wire`, `vesper_programs::local::talk`, `vesper_display::serve`, `display_link`). The display
listens on a Unix socket of a private folder (loopback on Windows) with a key made at the start; control opens one
stream; JSON lines go both ways, in order, with a sign of life every 2 s. A message that can't be written or read ends
the connection; control makes a new one and sends everything. One control at a time, the newest.

- Control sends whole states numbered in order, each after the documents it names. The display answers each number with
  *done*: its screens and outputs run and the plays it brought are open or have failed.
- A state that names a document the display lacks is refused and the one before stays on; control sends everything
  again, at most three times in a row.
- A state whose videos are still opening is held back for up to 400 ms, so the picture changes when the video can; then it
  goes on without them. A newer state replaces one held back.
- **The actor waits for nothing.** A command's result and its broadcast wait for *done*; the commands after it don't.
  Clients are told after 400 ms at the latest, results come after 30 s at the latest. So on one WebSocket, results can come
  out of order (they carry their command's number).
- While the display is away commands are answered at once and the state goes to it when it is back.

**Differences from §2.**
- *Done* is said for each state, not "up to number n": a state can be done while an earlier one's video still opens.
- The captions' settings and the recording's stay the display's files; control asks for them and changes them over the
  connection.
- One connection, not two. Previews and media-bin pictures go over it too, as base64. What they cost a click
  that comes at the same moment isn't measured; if it shows, they get a second connection.
- Signage runs on both sides from the same programme, which control sends whole: the display draws it, control tells the
  apps what is on. Before a changed programme go the documents of the old and the new one, so that neither is without.
- The bundle has the sound device in use, paths are looked at every 250 ms while a file is missing and every second otherwise.
- The shadow check runs on control's side, once for each state sent. The random walk of `vesper-show`'s tests is the
  comparison that stays when the check goes.
- Control knows the plays from what the display tells (at most every 50 ms while something plays, and at once when one
  opens, ends or fails). Transport commands are answered by the display.

**Measured, click to frame** (`cargo run --release -p vesper-server --example click_bench`): from sending `triggerSlide` on the
WebSocket until the newest frame of every 1080p60 screen shows the slide, 1,000 clicks 30 to 60 ms apart. Same machine as in
§8.2, load below 3 (7 at the first run), runs taken in turns. "Before" is the server after step 3. Milliseconds:

| Screens, songs | | Median | p95 | p99 | Longest |
|---|---|---|---|---|---|
| 1, 300 (3 runs each) | before | 4.46–4.61 | 5.77–5.88 | 6.38–6.48 | 12.95–16.03 |
| | after | 4.82–4.96 | 6.04–6.17 | 6.72–7.00 | 15.21–18.47 |
| 2, 2,000 (2 runs each) | before | 7.62–7.94 | 9.28–9.40 | 9.62–9.81 | 21.99–23.35 |
| | after | 8.11–8.37 | 9.64–9.92 | 10.21–10.61 | 25.00–28.01 |

The goal was at most 2 ms worse at p99; it is 0.3 to 0.8 ms. A command's answer takes 1.7–1.8 ms at p99 instead of 0.8: it now
comes when the display has the state.

From `triggerMedia` to a 1080p video's first frame on a screen that stood still: median 20–21 ms before, 22.6–22.9 after; p99
26–28 before, 28.8–29.9 after (1 screen, 60 triggers a run). Opening the file takes the same time (about 4 ms); the first
picture comes out of the GPU's decoder later when nothing was drawn just before: 13–15 ms instead of 9 until the display
drew a pass as it starts to open a video; that this wakes the GPU is a guess. With two screens (100 triggers, without that pass) there
was no clear difference: median 22.5–23.0 before, 22.6–24.3 after.

Not measured: Windows, a separate GPU, a busy machine, clicks while previews are watched, sound's delay from the click; and
late frames (E3) weren't measured again after these steps.

### 8.5 What steps 7 to 9 made
`vesper --role display` is a program of its own, started by the starter like the node and the desk. `--one-process` still has
everything in one, spoken with over the same connection.

**Step 7: sound and pictures lent to the desk and the switcher** (`vesper_display::lent`, `programs::sound`). Whoever wants the
program sound or a screen keeps a request open at the display (`GET /lent/sound`, `GET /lent/screen/{id}`). While one does, the
display has a private IDN source for it: on this machine only, announced and listed nowhere. The answer names its port, again
whenever it changes. It goes 5 s after the last taker.
- Blocks are sent as they are mixed and handed on as they are received: no buffer, resampling or delay compensation of ours.
- The desk opens an ordinary `Input` in its own process and passes each block to `Console::feed` there. A source nobody can
  see can't be chosen as a network channel by name; between the programs the sound goes over IDN only.
- The switcher takes a screen as an input by address and keeps it active. Another port after a restart: the old input is
  removed, then the new one put in its place.
- **The gate** that keeps the drawer out of the renderer's way: the display says when each pass over the screens ends and when
  the next is due, only while the drawer has work.

**Step 8: the program.**
- *Stop order:* desk (15 s), display (15 s), control (20 s), node (8 s); the service's limit is 65 s.
- *What it keeps:* two files in the starter's private folder, which goes with the starter, so a server started anew shows
  nothing, as ever. `display-show.jsonl` has what control sent, as it was sent; `display-now.json` where each play is, what is
  recorded and streamed, and the crash guard. Written off the drawing threads, at most four times a second. A new run takes
  them as if control had sent them.
- *The guard:* counted are runs that end within 10 s of putting something new on. After two in a row the plays of that state
  are left out, after three everything but the backgrounds, until something else is shown. A notice says so.
- *Control started again* hears the display's state first (`FromDisplay::Kept`) and goes on from it. No startup macros run, no
  input is turned on anew; delayed actions less than 5 s overdue run, others are dropped with a notice. What control doesn't
  know yet (signage, fonts, discovery server) it doesn't send, and the display keeps what it has.
- *A display that hangs:* control asks the starter to end it after 15 s of silence and one more try of 5 s. A
  drawing thread stuck in one pass for 30 s ends the program itself.
- *Inputs held:* while control is away no network input is closed for lack of use.
- *Ports:* not as planned. At its old port a source is found much **later** after a crash (6 s instead of 2 to 2.6; numbers
  below), so then each output takes any port. Only a planned stop writes the ports down (`machine/display-ports.json`); the
  next start asks for them again. Such a stop also tells receivers that the source is back soon (`Departure::Restart`).
- *Before the first picture* six are drawn and thrown away. After a crash no output, stream, recording or switcher gets a
  picture before the videos that were on are open and every image is decoded, 1.5 s at most (`ScreenRuntime::outgoing`). A
  first version left this out: a receiver that was already waiting got 2 to 6 empty pictures, and the video faded in again.
- *A display that crashes again within a minute* waits for the starter's usual times: at once, then 1, 2, 5, 10 and 30 s.
- *Settings:* the captions' and the recordings' files are where they were. Neither was ever part of the settings backups
  (the recordings' has stream keys); that hasn't changed.
- `/server/stats` shows control's memory, not the display's.

**Step 9: the picture while the display is away.**
- *Linux, driven directly:* the starter keeps each graphics card's open file (`vesper_programs::held`). The kernel shows
  a framebuffer for as long as that file is open. The new run takes the same file back, doesn't set the mode again when the
  output already runs as wanted, and flips to its first picture. The old pictures are removed 15 s later.
- *Windows:* the display says where on the desktop it has pictures. If it crashes, the starter puts plain black windows there
  (`vesper --black-cover`, no GPU), until the new run has its pictures in all those places, at most 20 s after it is ready.
- *Linux in a desktop session:* nothing; people see the desktop for a moment.

**Measured** (Linux, this machine; a debug build with the software renderer unless said otherwise). A video with sound plays, a
screen is recorded, an app is connected, a receiver on the same machine takes the screen over IDN (`display_program` tests):

| What was done | Goes on | Back | A receiver sees |
|---|---|---|---|
| display killed | node, desk, control, the app's connection | program 0.45 to 0.55 s, recording 0.55 to 0.70 s (a new file; both play) | 2.4 to 2.9 s without pictures and sound in 8 of 9 runs, 6.0 s in one |
| control killed | pictures, sound, the recording in its file | API 0.47 s | nothing: longest gap 34 ms in the pictures, 11 ms in the sound |
| both killed | node, desk | both 0.54 to 0.66 s | 2.9 s without pictures and sound |
| display killed three times in a row | the rest | 4.5 s with the starter's waits | only backgrounds, a notice; the next thing triggered shows |
| display stopped with SIGSTOP | the rest; the API's slowest answer 3 ms | 20 s | the source stands still, then 21 s without a picture in all |

The video went on where the clock said it would be, and no black or old picture came first.

**E1 again**, release build with the GPU, one 1080p60 screen: a receiver has its first picture 2.5 s after the kill (2.39 to 2.70
s in five runs, display alone or with control); the source is announced after 0.33 to 0.39 s, the receiver gives up the old one after
1.2 to 1.4 s and is connected 1.1 s later. When the starter waits before the restart, the picture is there 0.1 to 0.3 s after the source. In
all ten rounds the first picture was the whole one, text and video, 6 to 12 frames behind the clock, and none was black.

**The port** (IDN alone, a small program sending 1080p60, one round each, receiver on the same machine). Time from the end of the sender to
the next picture; the new one starts after the gap:

| The sender | Same port | Another port |
|---|---|---|
| killed, gap 0 / 0.5 s | **6.1 s / 6.1 s** ("no answer from the sender", idle timeout) | 2.6 s / 2.0 s ("nothing listens on its port") |
| closed with `Restart`, gap 0.3 s | **0.38 s** | 0.92 s |
| closed without a word, gap 0.3 s | 1.4 s | 1.4 s |
| private source on this machine, killed, gap 0 / 0.5 s | 0.28 s / 0.59 s | not measured |

**E3 again**, passes told over the connection, release build, 30 s each: one 1080p60 screen 0 late frames with and without thumbnails, 55
thumbnails a second (59 to 61 in one process); two at 30 fps none, 100 a second. So the passes' times are sent, and a fixed
pace wasn't tried. Video memory: 184 MB in the display as before, and 154 MB more in control, for the drawer's own GPU device.

**The program sound to the desk**, both programs with a hosted Node: a block is in the receiver's hands 0.06 ms after it was sent at the median, 15.8 ms at
most (while everything started). In 300 s of a tone the desk had no silence and no sample off the sine, and none again after the desk was killed.


### 8.6 Unproven or open
- **A projector.** This machine has none and no virtual one. Tried on its kernel: a framebuffer lives on while a copy of its
  open file is held. Not tried: that the output keeps its signal, that the first flip shows no black, Fill/Key pairs,
  that a card whose holder crashed can be driven through the held file.
- **Windows.** It type-checks for `x86_64-pc-windows-gnu`. Nothing was run there: not the display program, not the black
  windows.
- **Receivers on another machine, and other makers' receivers** weren't tried; the port table may differ for them.
- A receiver takes 2 to 2.7 s after a crash though the source is back in 0.4 s. That is the library's side.
- A hang is noticed after 20 s. Shorter would need another sign of life than the connection's.
- Whether the thrown-away first pictures cure the rare empty one on a loaded GPU isn't measured.
- The switcher and the desk with the display killed under a real sound card weren't listened to.

## 9. Decided and still open
- Decided: the last picture is held over a restart where possible; delayed actions less than 5 s overdue run, others
  are dropped with a notice; the drawer stays apart from the display.
- Decided: a recording of a *screen* ends at a display crash (at most the last fragment is lost) and goes on in a new file
  after the restart, until the switcher program exists. (Since 2026-12-29 the switcher program has these recordings: one
  file goes on, `docs/SWITCHER-PROGRAM-DESIGN.md` §5.)

## 10. What was not checked
- IDN's behaviour when a same-machine source is killed and returns was read from public documentation comments only;
  how long a receiver takes to reconnect needs the kill test.
- Windows: that an output window's loss shows the desktop follows from how it's built, not from a try.
