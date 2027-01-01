# The server as several programs

Decided 2026-12-27. A crash in one part of the Vesper server must not take the others down: the
room's sound, the stream, the screens and the apps' connections each keep going without the rest.

## The programs

One binary, `vesper`, one package, one installer, one service. What a process is, is its role:

| Role | What it holds | If it stops |
|---|---|---|
| **starter** (`vesper`, the service's main process) | nothing but the others' processes: starts them, restarts them, stops them in order | the service manager restarts it all |
| **node** | IDN's Node: the machine's key, its site membership, the link, the site clock | what runs keeps running; no new IDN connection until it is back |
| **control** | the API every app talks to, what is live, the Codex, users and pairing, the site's phones, the IDN Site Manager | the apps lose control; sound, stream and screens go on |
| **display** | rendering, videos, Vesper's own sound, outputs and displays | slides and their sound; every app stays connected |
| **desk** | Cantor's engine (`idn_mixer`), its files, what it gives the site's phones (mixes, mute) | the room's and the stream's sound |
| **switcher** | Transept's engine (`idn_switcher`), streams, recordings, also those of a screen; it runs with Transept off too | the streams and recordings, for a second or so |

The starter is separate from control because a service manager ends a service's other processes
when its main one ends: were control the main one, its crash would end the desk too. The starter
does so little that it has next to nothing to crash on: no GPU, no media, no IDN, no network.

Order of the work: starter and node, desk, display, switcher (its sound from the desk over IDN
needs IDN Beta92, which fixes small gaps at 24–30 fps). Vesper works after every step; a part not
split yet runs in control as before.

**Done:** the starter, the node program, the desk program, the display program and the switcher program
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
- With control gone, the desk mixes on. The phones' in-ear mixes keep playing; changing them,
  and the in-ear packs a browser sets, waits for control.
- The phones are the site's, in control: without the desk they pair, are renamed, archived and
  removed as ever, and a phone's session says there is no mix now. The desk hears of them with the
  rest of what control tells it.

## Display, switcher

Display: `docs/DISPLAY-PROGRAM-DESIGN.md`. The display program takes control's show state as a
stream of whole states and keeps the last one; control starts it again with what is live, a video
at the place it had reached.

Switcher: `docs/SWITCHER-PROGRAM-DESIGN.md`. It takes pictures, Vesper's sound and captions from
the display, the buses from the desk, and names and the library's scenes from control, and keeps
what it last had of each. The engine lets go of an input unused for about 10 s, and it can't come
back while the node **or the Site Manager** is away: the Site Manager looks names up, so a restart
of control blocks new connections by name on every machine of the site (measured by the IDN
maintainers, 2026-12-27). "Keep connected" holds a camera all the time, where the operator wants it.

## Services

One install does everything; what a server isn't meant for is turned off
(`crates/protocol/src/services.rs`, `crates/vesper-server/src/services.rs`): Screens, Cantor,
Transept and Codex each have a switch, Core (the API, the site, the node) has none.

- **Off means not running.** The starter doesn't start that program, and it takes no memory. Its
  settings and files stay. That is no crash: no restart, no notice, no black cover, no count;
  the program's state is `off`.
- **Which programs that is:** the desk with Cantor off; the display with Screens off; the switcher
  only with Transept *and* Screens off (it records and streams the screens too). A new server has
  Cantor off, so it starts without a desk program. The Codex is no program: its switch is the
  existing choice of the library a server shows, and only a server in another server's site has
  another one to go to.
- **One truth each, in a file:** `machine/services.json` (`{"off": ["screens"]}`) for the screens,
  Cantor's and Transept's own `enabled` for them. The starter reads them before it starts
  anything (`services::turned_off`); one that is missing or damaged keeps no program from running.
  After that control tells it (`FromProgram::Off`: the programs that are off, and no others).
- **Turning off** is refused while something uses it, unless confirmed. Then recordings are
  finished and streams closed by the program itself, and only then it is stopped
  (`ToProgram::Off`: nothing is kept for a next run; the outputs go rather than hold a picture).
- **Restarting** one (`FromProgram::Restart`) is a stop in order and a start. Core: the
  answer first, then the node program and then control; the others go on as when one crashes.
- **Asked while it is off**, everything answers at once: Cantor's and Transept's status with
  `enabled: false`, the rest `409` "… is off on this server: turn it on first".
- **Another server of the site** is asked and switched by the site's server over the box-to-Codex
  link (`vesper.codex.services`); a box answers it only to its own site's server.
- `--one-process`: Cantor and Transept are turned on and off in the process; the screens can't be.

## What is wrong on a machine

`GET /api/v1/server/faults` (`crates/vesper-server/src/faults.rs`) joins three things, each listed
once:

- **The machine's one list at its IDN Node** (`idn_node::host::Handle::faults`): the Node's own
  problems and those the desk and the switcher hand it themselves. Control asks the node program
  for it (`GET /node/faults`).
- **Crashes**, counted by the starter in its memory (`ProgramStatus::crashes`: the last hour, at
  most 128 a program). It is the one program that goes on when any other crashes, control too. A
  stop or restart somebody asked for isn't counted. The counts start anew with the server.
- **Services that are on and can't start**, with their `problem`.

A program that is down is one fault with its crashes in the text; once it runs again it moves to
the programs that restarted, for an hour. Another server of the site is asked over the same link as
its services (`vesper.codex.faults`).

## What must be shown to work

For each program: kill it hard, with sound playing, a recording running and an app connected.
Then: what kept going (measured in the recording: no gap), how long until it was back, that the
apps say so in plain words, and that nothing was left behind. The same by cutting control and node.
Vesper's sound to the desk may take at most 30 ms more than today.
