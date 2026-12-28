# The server as several programs

Decided 2026-12-27. A crash in one part of the Vesper server must not take the others down: the
room's sound, the stream, the screens and the apps' connections each keep going without the rest.

## The programs

One binary, `vesper`, one package, one installer, one service. What a process is, is its role:

| Role | What it holds | If it stops |
|---|---|---|
| **starter** (`vesper`, the service's main process) | nothing but the others' processes: starts them, restarts them, stops them in order | the service manager restarts it all |
| **node** | IDN's Node: the machine's key, its site membership, the link, the site clock | what runs keeps running; no new IDN connection until it is back |
| **control** | the API every app talks to, what is live, the Codex, users and pairing, the IDN Site Manager | the apps lose control; sound, stream and screens go on |
| **display** | rendering, videos, Vesper's own sound, outputs and displays | slides and their sound; every app stays connected |
| **desk** | Cantor's engine (`idn_mixer`), its files, its phones | the room's and the stream's sound |
| **switcher** | Transept's engine (`idn_switcher`), streams, recordings | the stream |

The starter is separate from control because a service manager ends a service's other processes
when its main one ends: were control the main one, its crash would end the desk too. The starter
does so little that it has next to nothing to crash on: no GPU, no media, no IDN, no network.

Order of the work: starter and node, desk, display, switcher (its sound from the desk over IDN
needs IDN Beta92, which fixes small gaps at 24–30 fps). Vesper works after every step; a part not
split yet runs in control as before.

**Done:** the starter, the node program, the desk program and the display program
(`crates/vesper-programs`, `vesper-server/src/programs/`, `docs/DISPLAY-PROGRAM-DESIGN.md`).

## Rules for every program

- **Started by role:** `vesper --role <name> …`, given its data folder, its internal address and a
  key made at each start of the starter, handed over on standard input or an inherited handle,
  never on the command line (other accounts can read those).
- **It runs without control.** It keeps its own files and its last settings, starts from them, and
  carries on when control goes. When control is back it takes what changed meanwhile.
- **Control finds it again.** Restarted, control connects to the running programs and reads their
  state; it never restarts a healthy one to get in step.
- **A crash is restarted** at once, then after 1, 2, 5, 10, then 30 s; a program that has run for a
  minute starts from the front again. The status says which program is down, since when, and why it
  ended; Site Manager shows it, and Oriel and Cantor | Live say what it means for the operator.
- **Same version only.** All come from one binary: an update stops and starts them all.
- **Stopping** the service stops switcher, desk and display first (recordings finished, files
  saved), then control, then the node. Each gets its own time; one that hangs is killed.
- **No orphans.** If the starter itself is killed, its programs end (Linux: the unit's control
  group; Windows: a job object that closes with it).
- **Tests** run a role in the test's own process or as the test binary started again with the role
  (as the media worker does already), so no test needs an installed service.

## The internal connection

Control ↔ program: HTTP and WebSocket on a private local socket (Linux: a Unix socket in the
runtime folder, mode 0600; Windows: loopback with the key), never reachable from the network.
Every request carries the key. Calls time out; a program that doesn't answer never blocks control.

Pictures and sound never go this way. They use IDN's connections between programs on one machine
(shared memory, on Linux GPU to GPU for pictures).

## Node

The same Node as today, state in `<data>/idn-node`, hosted by the node role through
`vesper-idn-host`. Every other program is its client (`Node::connect`), which IDN finds again by
itself. What IDN gives only to the program hosting the Node goes over the internal connection:
joining and leaving, remembered sites, the Site Manager beside it (`set_own_site_manager`), site
token checks, the link (enrolment, streams opened and served, the off-site library).
The Site Manager stays in control.

## Desk

- `vesper-server/src/cantor` becomes the crate `vesper-desk`, with what it needs of the server
  behind one trait.
- The desk program serves `/api/v1/cantor/…`, its sockets included, on the internal connection;
  control checks who asks and what they may do, then passes the request on. Paths and bodies stay
  as they are, so the apps don't change.
- Vesper's own sound reaches the desk as an IDN source on this machine. The stream takes the
  desk's buses the same way.
- What the desk needs of control comes the other way over the same connection: control's facts
  (the site, the media library's folder, where Vesper's sound is) as they change, kept as last
  heard while control is away, and a few calls with a limit each (tokens, the library's items).
- A desk that crashed comes back with its settings; talk and solo are off; a recording that ran is
  started again as a new one of the same channels, and people are told; a soundcheck, the player and
  exports are said as stopped.
- With control gone, the desk mixes on. The phones' in-ear mixes keep playing; changing them
  waits for control.

## Display, switcher

Display: `docs/DISPLAY-PROGRAM-DESIGN.md` (its steps 1–6 are built: the display is a crate that control reaches over a connection only, still in one process). Switcher: planned in detail when its turn comes. Known already: the display program takes control's show
state as a stream of whole states (as the render thread does today) and keeps the last one;
control starts it again with what is live, a video at the place it had reached. The switcher keeps
every input a show may need connected (`keep_active`): the engine lets go of one unused for about
10 s (an input counts as used while its scene is on program or preview), and it can't come back
while the node **or the Site Manager** is away: the Site Manager looks names up, so a restart of
control blocks new connections by name on every machine of the site (measured by the IDN
maintainers, 2026-12-27). A separate node doesn't cover that; `keep_active` does. The same goes
for the desk's and the display program's network sources: hold what a show needs.

## What must be shown to work

For each program: kill it hard, with sound playing, a recording running and an app connected.
Then: what kept going (measured in the recording: no gap), how long until it was back, that the
apps say so in plain words, and that nothing was left behind. The same by cutting control and node.
Vesper's sound to the desk may take at most 30 ms more than today.
