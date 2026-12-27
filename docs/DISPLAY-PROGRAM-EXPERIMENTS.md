# Display split: experiments state on 2026-12-27

Stopped part-way. Design: `DISPLAY-PROGRAM-DESIGN.md` (section numbers below are its). Code: this branch. It is not for merging.

| Experiment | State | Answer so far |
|---|---|---|
| Shadow check | 200 random states done; the existing server tests NOT run with it | §2.2's list is not enough; with the additions below, part of the documents drew the same in all 200 states |
| E1 time to first picture | NOT measured. The program is written and compiles, never run | none; only start-up log times below |
| E2 state over a socket | back-to-back runs done; paced runs (a click now and then) not | well under the 2 ms target; do not send the whole collection per click |
| E3 GPU sharing | alone, today's thumbnails, second renderer in the same process: done. Second process: one 10 s run. Switcher load: not run | an unpaced drawer hurts the screens; today's thumbnails do not |

Machine: 16 hardware threads, one GPU (AMD Radeon 680M, built in). No separate GPU, no projector: neither was tested, nor Windows.
Other projects were compiling during most of the time; the load average stands with each number.

## 1. Shadow check
**How.** `src/shadow.rs` makes the message a display program would get (state + documents, to JSON and back), builds a
partial `ShowData`, plans every screen and `live_context` from it and compares with the real plan. Three levels: `Design`
(§2.2 read literally), `Fixed` (with what was missing), `Whole` (all documents; the control). The unit test
`shadow::tests::a_random_walk…` walks a made-up 40-song show at random. `VESPER_SHADOW=<file>` does the same inside a
running server or test.

**Result**, one seed, 200 states, debug build:

| Level | States drawn the same | Largest documents (state: 4,138 B) |
|---|---|---|
| Design | 13 of 200 | 42,227 B |
| Fixed | 200 of 200 | 48,607 B |
| Whole | 200 of 200 | 267,809 B |

One seed of a walk I wrote is not proof: it only finds what the made-up show contains. Signage, captions, live sources and
real tests are what the missing server-test run would add.

**Missing from §2.2, seen as differences** (what `Fixed` adds):

| Missing | What went wrong | Send |
|---|---|---|
| `ShowSettings` | licence line gone from the CCLI text; media fades 0.5 s instead of 1.5 s | the settings document |
| Playlist beyond "rows around the cursor" | current header missing (elements shown/hidden wrongly) | the whole playlist node in use |
| Names of playlist items | "next" shows the link's old name, the presentation is not sent | rows with their names filled in |

`Fixed` also sends the following, from reading the code. They were not separated out in the run, so I cannot say which
of the 187 differing states each one caused:
- the playlist of the live **slide** as well as of the **position** (they differ when an announcement is triggered);
- themes named by `template_origin` of slides and presentations (second-language style).

Both levels already send the cursor (`ShowState.sent`): on partial data `cursor()`/`step()` skip presentations that are not
there, and the design must send it too.

**From reading only, not tested:**
- `content_generation` is in every fingerprint, so it must be sent, or derived from the document hashes.
- Asset paths: `asset_path()` checks the file each time; a sent table is fixed until the next bundle. Media-only changes,
  macros and clear groups swap data without publishing, so they must send a bundle too.
- After planning, the render thread still looks up asset files, video elements, live fills, masks and `prefetch_next`.
- The server sets data before it opens videos and publishes: for a moment data is newer than the state.

**Verdict so far:** the partial set looks workable with the additions. Not settled until the server tests have run with it.

**To finish** (the test's seed overflow is fixed in the branch, but that one-line fix has not been compiled; compiling the
server's unit tests needs over 8 GB, so `light.sh` kills it):
```sh
cd <checkout of exp/display-split>          # first: scripts/fetch-propresenter-proto.sh
cargo test -p vesper-server --lib --test server --no-run
SHADOW_STEPS=4000 cargo test -p vesper-server --lib shadow -- --nocapture      # 20 seeds; must report no Fixed/Whole difference
VESPER_SHADOW=/tmp/shadow.jsonl cargo test -p vesper-server --test server -- screen_ screens_in_step:: stage:: looks:: \
  themes:: live_data:: masks:: builds:: chords:: signage:: media_ video:: images:: language:: macros:: show_ captions:: live_so
python3 crates/vesper-server/examples/display-split/shadow_summary.py /tmp/shadow.jsonl
```
Any `Fixed` line there is a further gap; a `Whole` line means the cut or JSON is at fault. Differences marked stale come
from the moment between a data swap and its publish.

## 2. E1: time to first picture (not measured)
Only this is known, from server logs of ordinary clean starts on warm disk cache (200 songs, two 1080p60 screens, IDN outputs, load about 4,
one start): documents loaded 23.996, renderer ready 24.031, outputs started and API listening 24.033, video open 24.102:
**0.11 s from documents loaded to video open**. The time from process start to documents loaded is not in it. One start under
load about 40 with an empty show took 3.1 s between "no audio device" and "using adapter", so a busy machine can break the
1.5 s target by itself. It says nothing about when a receiver sees the name or a picture again.

`VESPER_RESUME=<file>` (`src/resume.rs`) keeps the state 4 times a second and comes back with it, the video at the place it would
have reached; it compiles and is **untested**. `VESPER_T0` prints `MARK <step> <ms>` lines for the breakdown.

**To finish** (`bwrap` gives the run its own network, so no other Node or receiver is involved; discovery works there):
```sh
cargo build --release -p vesper-server --bin vesper
cargo build --release -p vesper-server --examples
D=/tmp/e1; X=crates/vesper-server/examples/display-split; R=$PWD/target/release
python3 $X/make_show.py $D 1 200 60
for m in "" "--resume /tmp/e1-state.json"; do
bwrap --dev-bind / / --tmpfs /run/user/$(id -u) --unshare-net --die-with-parent \
  $R/examples/restart_probe run --server $R/vesper --data $D --port 5777 --rounds 10 $m --log /tmp/e1-log -- \
  --no-displays --audio-device "" --no-site-manager --no-media-prep --idn-programs <folder of IDN's helper programs>
done
```
Without `--resume`: today's server, the slide asked for as soon as the API answers. One JSON line a round, ms since the kill
(the MARKs: ms since the start); `videoOffFrames` = how far the video is from where it should be. Check in the first
round that the receiver finds the source: that path has never run.

## 3. E2: state to another process (`examples/state_ipc.rs`)
Unix socket, two processes, release build. Timed from before serializing to after parsing and building the documents.
200 made-up songs, ms:

| Message | Size | Times | Quiet (load 6.9): p50 / p99 / max | 8 busy threads (load 3.3 at start): p50 / p99 / max |
|---|---|---|---|---|
| State | 1,903 B | 10,000 | 0.013 / 0.030 / 0.210 | 0.020 / 0.030 / 0.865 |
| State + every document it refers to | 29,448 B | 10,000 | 0.293 / 0.659 / 1.353 | 0.384 / 0.855 / 1.938 |
| State + whole collection | 2,481,612 B | 20 | 45.1 / 55.0 / 61.0 | 58.4 / 77.0 / 81.7 |

One (Instant, clock) pair was at most 0.011 ms off in 200,000; the tightest of 32 showed 0.000 ms.

**Verdict:** the 2 ms target holds for the message itself. Whole collection: fine once, by hash; not per click. Caveat: these
were sent back to back, which keeps both processes awake. A click after a pause also pays for waking the other process:
the paced runs were cut off (100 s limit, then stopped) and gave no numbers. **To finish** (about 1 to 3 minutes each):
```sh
target/release/examples/state_ipc --every 5000 --count 10000
target/release/examples/state_ipc --every 5000 --count 10000 --busy 8
target/release/examples/state_ipc --songs 3000 --count 100
```

## 4. E3: late frames beside other GPU work
**How.** `late_frames.py`: release server, IDN outputs without a receiver, slide text over a looping 1080p60 video; counts from
`GET /api/v1/server/stats` before and after. "Late" = the picture was ready after its frame was due and the previous one was
sent again. The server skipped no tick in any run (`lateTicks` 0). Thumbnails: "today" = the server's own API; "drawer" = a second renderer on its own
thread in the server's process, 320×180, without a pause (835 to 861 a second in one run). Per minute:

| Case | Load | Pictures/min of 3,600 (each screen) | Late/min, screen 0 / 1 | p95 render ms, 0 / 1 | Server's GPU memory (VRAM + GTT) | Thumbnails/s |
|---|---|---|---|---|---|---|
| 2 screens 1080p60, alone (60 s) | 2 to 5 | 3,294 | 2,867 / 3,293 | 16.2 / 21.9 | 184 + 85 MB | – |
| same + today's thumbnails (45 s) | 5 to 7 | 2,847 | 2,649 / 2,845 | 16.9 / 22.5 | 184 + 82 | 0.6 |
| same + drawer (60 s) | 6 to 7 | 2,286 / 2,280 | 2,126 / 2,278 | 18.1 / 28.2 | 440 + 87 | not logged |
| 1 screen 1080p60, alone (45 s) | 4 to 6 | 3,603 | 4 | 11.7 | 184 + 79 | – |
| same + today's (10 s) | 8 | 3,606 | 18 | 12.3 | 184 + 79 | 121 |
| same + drawer (10 s) | 8 | 3,060 | 1,176 | 16.5 | 184 + 84 | not logged |
| same + second **process** at 130/s (10 s) | 7 | 3,630 | 258 | 12.8 | 184 + 79, the other 144 + 72 | 129 |

2 screens at **1080p30** (10 s each, load 6 to 8; pictures of 1,800 a minute):

| Case | Late/min, screen 0 / 1 | p95 render ms, 0 / 1 | Thumbnails/s |
|---|---|---|---|
| alone | 0 / 0 | 14.9 / 20.5 | – |
| today's thumbnails | 0 / 0 | 13.8 / 19.1 | 140 |
| drawer without a pause | 30 / 198 | 17.6 / 26.2 | not logged |

The 10 s runs are scaled to a minute from few events: read them as "none", "some", "many". The brief's minute was used only where shown.
The rows with today's thumbnails and the drawer do not do equal work (121 to 140 against about 850 a second).

**What it says**
- **Two 1080p60 screens with a video do not hold 60 on this GPU today**, with nothing beside them: about 55 pictures a second,
  nearly all late. So the brief's case cannot show whether a drawer adds late frames; one screen, or two at 30, can.
  The GPU sat at 400 MHz (median) and 11 to 29 % busy in those runs, so its power saving may be a cause; not looked into.
- Today's thumbnails cost the screens nothing measurable, because they wait for the live screens. The other side: with the
  two 1080p60 screens they almost stop (0.6 a second).
- A second renderer does not wait for the screens. Without a pause it causes late frames in all three setups.
- At today's rate, a second process still had 258 late a minute against 4 to 18: from a single 10 s run, so a hint only.

**What should change in the design (§ "drawer")**: do not give the drawer free use of the GPU. Either thumbnails stay on the
display's render thread while something moves, or the drawer is paced and pauses while a video or transition runs.
Two renderers in one process also share one device, so a lost device hits both (from reading).

**To finish:** a minute each, on a quiet machine, with the drawer at today's rate too:
```sh
X=crates/vesper-server/examples/display-split; export BIN_DIR=$PWD/target/release IDN_PROGRAMS=<folder of IDN's helper programs>
python3 $X/make_show.py /tmp/d1x60 1 50 60; python3 $X/make_show.py /tmp/d2x60 2 200 60; python3 $X/make_show.py /tmp/d2x30 2 200 30
for d in d1x60 d2x30 d2x60; do for c in "alone 60 /tmp/$d" "http 60 /tmp/$d" "drawer 60 /tmp/$d 130" "drawer 60 /tmp/$d" \
  "process 60 /tmp/$d 130" "process 60 /tmp/$d" "switcher 60 /tmp/$d 130"; do
  bwrap --dev-bind / / --tmpfs /run/user/$(id -u) --unshare-net --die-with-parent python3 $X/late_frames.py $c; done; done
```
Needs `vesper` and `gpu_load` built from the branch as in E1 (a drawer rate needs a `vesper` built from the branch's end; the one
measured here was older and always ran without a pause). Also open: a separate GPU, a receiver connected (encoding), Windows, a projector.

## Not checked
No clippy run and no existing test has been run on the branch. `cargo check` of the library, tests, examples and programs passed before the last
small changes to the test file; library, examples and programs passed after them.
