# The display program: design
For `docs/PROGRAMS-PLAN.md`, step "display". Written 2026-12-27 from main `3d459a9a`, by reading only: nothing here
was built or run. Numbers marked **target** are goals still to be measured.

Paths are under `crates/vesper-server/src/` unless they start with `crates/`. "Control" and "display" are the two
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
   else. That is a separate, last step (§6.3) and an maintainer's choice.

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
| `gateways` | D for now | later the switcher program |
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
- a second device, font set and decode cache: **estimate 150–300 MB of memory, to be measured** in E3;
- live frames lose their strict priority over thumbnails: they now compete in the GPU driver (E3).
- until the drawer is its own process, a driver fault in a thumbnail takes control down (screens go on, apps
  reconnect). That is the reason for step 10.

First it is a thread in today's process, sharing the one device (`crates/render/src/lib.rs:84-106` allows many
renderers per process on one device). That adds no new way to crash and proves the cut. A
process of its own ("draw") can follow at any time, as nothing but `ThumbJob` crosses.

**Live previews** are different: they show what the display really shows, so JPEGs are made in the display from
`latest` (`preview.rs`) and go to control over a local connection. That is tens of KB each, a few per second. This is
a picture on the private connection, against the plan's wording ("pictures never go this way"); I'd make this one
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
  about 5 s run, older ones are dropped with a notice. (A macro firing a minute late in a service is worse than one
  that didn't.) **Maintainer's word wanted.**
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
- **Delay:** a lane of this work measured the desk with an in-process feed against an IDN source from another process:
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

I found no measurement of today's start time, so the 1.0 s in row 2 is a guess. If the GPU and fonts take 3 s, the
whole table moves, and §6.3 becomes necessary rather than nice. E1 measures it.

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
  than the restart itself (E1). **Proposal:** the starter holds a duplicate of the opened graphics device. As long as
  one holder is left, the last framebuffer should stay on screen. The new display gets it back and takes over with its
  first picture. This follows from how the kernel ties framebuffers to the open file; **not tried here** (E1).
- **Windows, and Linux with a desktop:** the window goes and people see the desktop. A small black cover window behind
  it, held by the starter or a helper, gives black instead. The last picture isn't possible that way without a copy
  per frame.

**maintainer's choice:** last picture (Linux) / black (Windows), or black on both.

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
| 0 | Experiments E1–E3 below; no product code | – | – | whether targets and the drawer hold |
| 1 | Shared clock, epoch given from outside, play IDs and change numbers that don't repeat, levels and transports into the state | 300–500 | low | state can be written down and read back: a test saves, loads and compares |
| 2 | Drawer: thumbnails, editor pictures, exports, slideshow stills on their own renderer and thread | 400–600 | low–medium | live frames no longer wait for a thumbnail; late frames under a thumbnail load, before/after |
| 3 | Bundle: type, builder, partial `ShowData`, path table. A **shadow check** in debug and tests: plan every screen from full data *and* from the bundle, compare fingerprints | 1,000–1,500 | medium | the bundle is complete, over all existing tests |
| 4 | Player follower and events; actor no longer touches players, sound or `ScreenRuntime`. Still one process, plain channels | 1,500–2,500 | **high** | A/V tests, clicks during video opening, ends, seek, playlists |
| 5 | Crate `vesper-display`; planning code both sides need goes to a shared crate | 300–600, ~12,000 moved | medium (merges) | nothing in the display can reach `Shared`: the compiler says so |
| 6 | The connection: serialize, one ordered stream, status back; default in tests | 600–900 | medium | click-to-frame within 2 ms of step 5 |
| 7 | Program sound and wanted screens as IDN sources; switcher and Cantor use them | 400–600 | medium | delay ≤ 30 ms, no clicks over an hour |
| 8 | Role `display`: own process, last state in a file, coming back, crash-loop guard, held inputs, notices, stop order | 700–1,000 | **high** | the kill tests, Linux and Windows |
| 9 | Picture held over a restart (§6.3) | 200–500 | medium (hardware) | a real projector keeps its signal |
| 10 | Later: drawer as own process; gateways to the switcher | 300 + 800 | medium | recording survives a display crash |

- Steps 4 and 5 touch `actor.rs`, `engine.rs`, `sound.rs` and `element_video.rs` almost everywhere. **No other lane
  should work in these files meanwhile.**
- Moved in step 5: `engine`, `outputs`, `playback`, `sound`, `live_sound`, `element_video`, `live_sources`,
  `captions`, `audio_inputs`, `preview`, `gateways`, `displays` (12,304 lines) and part of `signage`. Needed by both
  sides: `show` (state and planning), `stage`, `live`, `timers` (6,114 lines).

### Experiments (before step 1)
- **E1, today's server, real projector or monitor and an IDN output, video playing:** `kill -9`, start again by hand.
  Time to: process ready, IDN name back, first picture, projector showing it. Then again with a second process holding
  a duplicate of the graphics device: does the last picture stay?
- **E2, a 100-line program:** a real `ShowState` and one presentation through JSON and a Unix socket / Windows
  loopback, 10,000 times, on a busy machine: 50th and 99th percentile.
- **E3, two GPU users:** server playing 1080p60 on two screens, plus a second process drawing thumbnails and a
  switcher picture without pause. Late frames a minute and memory, against today's same-process case. On an integrated
  GPU too, as church PCs have them.

### The riskiest assumption
**That a partial `ShowData` draws exactly what the full one draws.** If it is wrong, it is wrong *quietly*: a stage
display with no "next slide", a condition that never becomes true, one message missing its theme. A crash or a delay
is seen at once; this is seen on a Sunday.

**Smallest test:** no split and no protocol. Build the bundle's `ShowData` inside today's server, call
`plan_screen`/`plan_stage` with both, compare `ScreenPlan` fingerprints for every screen (and the `live_context` values, which conditions read), and run the existing test
suite. That is about 300 lines (a rough cut of step 3) and gives a list of what's missing. If that list is long and
scattered, the fallback is to send the *whole* open collection's documents by hash (more memory, same protocol, no
partial data).

Next in line:
1. **Time to picture after a kill** (E1): if the start takes 5 s rather than 1.5 s, the split protects control but not
   the audience, and step 9 or cut D gains weight.
2. **Two processes on one small GPU** (E3): if late frames rise, the drawer must pause while a video plays, or stay in
   the display with the plan's cut.
3. **Step 4's timing:** opening, latency-aligned start and transition start are finely tuned across the actor and
   `playback.rs`; A/V tests are the only guard. Run them on real hardware before step 5.

## 9. Questions for the maintainer
1. While the display restarts: last picture on Linux projectors and black on Windows, or black on both?
2. Delayed actions overdue when control comes back: run if under 5 s late, else drop with a notice?
3. A recording of a *screen* ends at a display crash (at most the last fragment is lost) and goes on in a new part
   after the restart, until the switcher program exists. Acceptable?
4. Drawer apart from the display (more memory, safer screens), instead of the plan's cut?

## 10. What was not checked
- Nothing was run. I found no record in `docs/` of the display part's start-up time or of click latency.
- IDN's behaviour when a same-machine source is killed and returns was read from public documentation comments only;
  how long a receiver takes to reconnect needs the kill test.
- Windows: that an output window's loss shows the desktop follows from how it's built, not from a try.
- Line numbers are main's at `3d459a9a`. The node and desk lanes will shift `lib.rs`.
