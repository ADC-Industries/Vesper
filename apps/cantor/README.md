# Cantor | Live (Vesper Cantor's live sound desk app)

The control app of Cantor, Vesper's sound desk. The desk's engine (IDN's `idn-mixer`) runs inside
the Vesper server (`/api/v1/cantor`, `docs/CANTOR-PLAN.md`); this app is a remote control for it,
in Oriel's look: a Svelte 5 + TypeScript web app on the public API, wrapped in a Tauri v2 shell
for the desktop. It has its own installers and its own version (0.1.0 to start), and the Vesper
Launcher installs and updates it as a product, as it does Oriel and Transept.

Names: users see **Cantor | Live** (`src/lib/config.ts`: `APP_NAME` and `APP_FULL_NAME`
"Cantor | Live", `PRODUCT_NAME` "Vesper Cantor", the family). The identifiers stay: the folder, the
`/api/v1/cantor` routes, `localStorage` "cantor.", and in `src-tauri/tauri.conf.json`
`productName` "Vesper Cantor" (Tauri names the `.deb` package, the Windows install folder and
uninstall key after it: renaming it would break updates), identifier `org.vesper.cantor`, program
`vesper-cantor`. The window title and the desktop entry's `Name` say "Cantor | Live"; the Windows shortcuts
(`src-tauri/windows/hooks.nsh`) say "Cantor Live" (a file name can't hold "|").
"Cantor | Studio" is a future program's name.

## What it does so far

- **Connect and sign in** as Oriel and Transept do, with the shared connect screen
  (`@vesper/ui`'s `ConnectScreen`): this PC's server, the linked ones, the ones on the network,
  an address; pairing with the server's code or a site admin's approval. A PC whose Vesper
  Launcher is in a site gets its Cantor key from the Launcher (per-app keys, `@vesper/client`'s
  `LauncherKeys` for "cantor", the shell's `launcher_app_key` commands); without one, Cantor pairs
  by itself. Its servers and keys are its own (`localStorage` "cantor.").
- **Roles** as in Oriel: operators mix, recall snapshots, solo and talk; admins also change the
  routing, Config, the outputs and save or delete snapshots. Routing and Config tell operators
  that a site admin changes them. A viewer (a site with user accounts and nobody signed in, or a
  viewer user) is told so and may sign in.
- **The header** from the owner's design (CantorConsoleB): the Cantor mark, Console / Routing /
  Phones / Recordings / Config (the page is kept in the URL hash), the server's name, the **Snapshot** menu (the
  snapshot recalled last on its button; the desk's snapshots listed; recall and the rest come
  with the console) and the connection badge (click: disconnect). The window's title is
  "Cantor Live — <server>". Cantor off on the server: admins get **Turn on**
  (`PUT /api/v1/cantor`), operators a message. A lost connection shows a Reconnecting banner;
  a desk that doesn't run, the server's reason.
- **Recordings** (`src/lib/recordings/`; operators): the header's **Record** button (Stop with the
  running time; stopping asks twice), which channels are recorded (all in use by default) and
  the name; the recordings list (name, date, length, size, tracks, where kept, a waveform from
  IDN's peaks; "growing" while recorded) with rename (the library title) and delete (confirmed).
  **Virtual soundcheck**: the room hears a recording instead of the stage; play, pause, stop and
  scrub on the waveform; a slow section loop (0.5–1.5×, pitch kept); keep a channel live, per
  channel; a banner under the header on every page while it runs; not while recording.
  **Load the desk from this recording** saves the desk as it was recorded as a new snapshot and
  recalls it only on a second confirmation. Recordings go to the Codex's media library as one
  item of kind `recording` when this server hosts the Codex, else into the desk's own folder.
- **Warnings** (`src/lib/alerts/`), under the header on every page, never over the faders: a
  recording that stopped by itself or didn't start (which, since when, why, what was kept and what
  to do; until **Dismiss** or until a recording runs again; the server keeps it, so every window
  and one opened later shows the same), the desk's changes not being saved, the disk for
  recordings almost full while one runs (what is left, in space and time), a recording that goes
  on with part of it maybe not on the disk, and plugins that don't work, with their channel or bus
  (which plays without them, and without all its plugins when one can't be loaded; these four go by themselves
  once it is over).
- **The status line** at the bottom: how the desk stands, and while it runs its sample rate,
  block size and round trip.
- **Console** (`src/lib/console/`): the fader layers (Inputs 1–16, 17–32, custom layers, DCAs);
  channel strips with name, colour, number, the 48V / Gate / Dynamics / FX and IEM badges, the
  EQ thumbnail, a pan you drag, the fader on the design's dB law with its meter and gain
  reduction, Mute and Solo; the bus section (Aux, Groups, Effects, Matrix, paged to the desk's
  16 / 8 / 8 / 8) and the Main and Stream masters; sends on faders ("Sends" on an aux, FX or the
  stream, with its banner and "Back to the main mix"); the mute groups; the phones fader with
  PFL / AFL, "In your headphones: …" and Clear solo; Talk to the wedges, the in-ears or the
  room, held (this computer's sound through `console/pcAudioPort.svelte.ts`). Up / Down nudge the
  selected fader (Shift: 0.1 dB), Left / Right select the strip beside it. The selected
  channel's rack is a frame until the channel window comes. The **Snapshot** menu recalls (with
  the snapshot's kept fade); admins add, copy, update and delete (with a confirmation).
- **Routing** and **Config**: empty pages in this build ("coming in this build").
- **Phones** (`src/lib/devices/`): the musicians' phones over IDN Voice (`/api/v1/cantor/voice…`,
  protocol README "Cantor ▸ Phones"). The phones are the site's (`/api/v1/phones…`, "The site's
  phones"): paired once, named, archived and dated in Vesper Site Manager ▸ Devices. Operators
  add a device here too (its name, then its QR code and pairing code), mute it, hold Talk per
  phone or Talk to all (this computer's talkback microphone into the in-ear mixes), tick the
  mixes each phone may use; mark the aux buses that feed in-ear packs and tick which of them a
  tablet's browser may set (its page is `/mix/` on the server); send the phones' talkback to aux buses, or to the main mix or the
  stream after a warning; solo it for the headphones; change any in-ear mix's levels and see who
  listens. Admins also remove a phone (from the whole site) and set the talkback channel up
  (name, latency mode, desk channel). The page reads the phones again on the desk's events, and
  every 10 s while open.

The shell's decisions are pure functions in `src/lib/logic.ts` (unit tested). It reads
`GET /api/v1/cantor` (`CantorState`: Vesper's `CantorStatus` and the desk's state) on every
(re)connect; `cantorChanged` (`@vesper/client`'s `onCantorChanged`) keeps the status current, and
when the desk's state `version` moves the state is read again (a command's answer carries it
too). The desk's state is the engine's own JSON, read defensively (`deskInfo`, and the Console's
`readDesk`).

## Developing

```sh
npm ci                      # once, at the repository's root (npm workspaces)
cd apps/cantor
npm run dev                 # http://localhost:5175, /api proxied to VESPER_SERVER (default 127.0.0.1:5555)
npm run check               # svelte-check (+ the shared packages')
npx vitest run              # unit tests
npm run build               # dist/
npm run shots               # screenshots against Oriel's stub server (test/stub/cantor.mjs adds Cantor's routes;
                            # SHOTS_PICTURES=failed keeps only failed steps' pictures)
```

## Desktop app

Built like Oriel's (WebKitGTK development packages on Linux; see `apps/oriel/README.md`):

```sh
packaging/cantor/build.sh linux      # .deb + .AppImage
packaging/cantor/build.sh windows    # NSIS installer, cross-built
```

The Linux `.deb` depends on GStreamer's base and good plugins (WebKitGTK plays and records sound
with them: the engineer's headphones and talkback come over the network) and on `libasound2`:
the desktop app plays the headphones as IDN media itself (`src-tauri/src/phones.rs`: the desk's
headphone bus through the PC's IDN Node, on the output chosen in Config; building it needs
ALSA's development files, `libasound2-dev`), falling back to the socket's web audio by itself.
Releases:
`scripts/release.sh cantor <version>` (tag `cantor-v<version>`; `docs/PACKAGING.md`).
