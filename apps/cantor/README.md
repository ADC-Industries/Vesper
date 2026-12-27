# Vesper Cantor (sound desk app)

The control app of Cantor, Vesper's sound desk. The desk's engine (IDN's `idn-mixer`) runs inside
the Vesper server (`/api/v1/cantor`, `docs/CANTOR-PLAN.md`); this app is a remote control for it,
in Oriel's look: a Svelte 5 + TypeScript web app on the public API, wrapped in a Tauri v2 shell
for the desktop. It has its own installers and its own version (0.1.0 to start), and the Vesper
Launcher installs and updates it as a product, as it does Oriel and Transept.

Names: `src/lib/config.ts` (`APP_FULL_NAME` "Vesper Cantor", `APP_NAME` "Cantor");
`src-tauri/tauri.conf.json` (`productName` "Vesper Cantor", identifier `org.vesper.cantor`,
program `vesper-cantor`).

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
  Config (the page is kept in the URL hash), the server's name, the **Snapshot** menu (the
  snapshot recalled last on its button; the desk's snapshots listed; recall and the rest come
  with the console) and the connection badge (click: disconnect). The window's title is
  "Vesper Cantor — <server>". Cantor off on the server: admins get **Turn on**
  (`PUT /api/v1/cantor`), operators a message. A lost connection shows a Reconnecting banner;
  a desk that doesn't run, the server's reason.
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
npm run shots               # screenshots against Oriel's stub server (test/stub/cantor.mjs adds Cantor's routes)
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
