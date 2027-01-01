# Vesper command lines

Every command each Vesper program has today, plus proposed ones to discuss. Nothing under
**Proposed** is built yet.

Products first, then developer tools. Defaults are in brackets.

---

## Vesper Launcher: `vesper-launcher`

The Launcher installs, updates and monitors the Vesper products on a machine. Run without a
command it is the Launcher service. Its commands talk to that service, or to the Vesper server on
the same machine.

### Commands

| Command | What it does |
|---|---|
| `vesper-launcher join [CODE]` | Joins this machine to a site, for a headless box or server. `CODE` is the pairing code shown in Vesper Site Manager or by `site create`; without one, an admin approves the machine in Vesper Site Manager ▸ Devices. |
| `vesper-launcher leave` | Leaves the machine's site: the site's server removes this PC (its keys revoked there), this machine forgets its keys (the Launcher's and the app keys it holds), and what needs a site stops (a display box's Vesper Mosaic, set up again once the machine joins a site). Asks first on a terminal. A site's server that can't be reached is said so: the machine leaves all the same, and an admin removes the PC in Vesper Site Manager ▸ Devices. Not in a site: a join waiting for approval is taken back. On the PC whose own Vesper server runs the site it refuses and says why (the site keeps running there and the PC would join it again by itself). |
| `vesper-launcher status` | The site this machine is in (or none, or a join waiting for approval), its role, the Launcher's version, and each product's version and state (running, stopped, installed, not installed, …). On a server also the address of the site's pages for a web browser (`/admin/`), and a note for each app that couldn't be installed yet. |
| `vesper-launcher site info` | The site this machine is in: its name, the site's server and address (`host:port`), this PC's id and role, which keys it holds (Launcher, Oriel; by key id), when it joined and when the Launcher last reached the server. |
| `vesper-launcher site create` | On a headless server: names this server's new site, then prints the first PC's pairing code, its role (Admin until the site is set up, then Operator) and how to use it. Run it again to see the current code. |
| `vesper-launcher admin-password reset` | Sets a new admin password on the Vesper server on this machine (only the server machine may reset it). Asked twice without echo on a terminal; in a script, read as one line from standard input. |
| `vesper-launcher --verify <PACKAGE> [--signature <FILE>]` | Checks a downloaded Vesper package's signature against the configured keys and prints what it is. |

### Options

| Command | Option | Meaning |
|---|---|---|
| `join` | `--server <HOST>` | The site's server [the only Vesper server found on the network] |
| | `--role presentation\|display` | The machine's role, set first (`display` = a Mosaic display box) |
| | `--no-wait` | Don't wait for an admin's approval |
| | `--api <ADDRESS>` | The Launcher service's local API [127.0.0.1:5556] |
| `leave` | `--yes`, `-y` | Don't ask first (required in a script) |
| | `--api <ADDRESS>` | The Launcher service's local API [127.0.0.1:5556] |
| `status` | `--json` | Print only JSON: `{site, join, role, roleName, launcherVersion, products: [{product, name, installed, version, state}], adminUrl, notes}` (`site` as `site info --json`'s, or `null`) |
| | `--api <ADDRESS>` | The Launcher service's local API [127.0.0.1:5556] |
| `site info` | `--all` | Also every other site seen on the network (mDNS): each one's name, server and address |
| | `--json` | Print only JSON: `{site, others?, problem?}` (`site`: `{siteId, siteName, serverName, serverId, server, address, pcId, role?, launcherKey, appKeys: [{app, keyId}], joinedAt, lastReached?}` or `null`; `others` with `--all`: `[{name, server, address}]`) |
| | `--api <ADDRESS>` | The Launcher service's local API [127.0.0.1:5556] |
| `site create` | `--name <NAME>` | The site's name (asked on a terminal; required in a script) |
| | `--host <HOST>` | The name other PCs reach this server by [this machine's name] |
| | `--server <URL>` | The Vesper server on this machine [http://127.0.0.1:5555] |
| | `--json` | Print only `{site, code}` |
| `admin-password reset` | `--server <URL>` | The Vesper server on this machine [http://127.0.0.1:5555] |
| service (no command) | `--config <FILE>` | Configuration file (JSON) |
| | `--log-file <FILE>` | Also write the log here (Windows' scheduled task uses this) |

---

## Vesper server: `vesper`

The headless render and playout server. Run without a command it is the server. The Launcher
normally starts it with the right options.

### Commands

| Command | What it does |
|---|---|
| `vesper --data <DIR> [options]` | Runs the server. |
| `vesper prepare-gpu [--software]` | Has the graphics driver compile the server's shaders into its cache, says in one line what came of it, and ends (exit 1 when it couldn't). The installers run it; it counts only for the account that runs it (docs/PACKAGING.md, "The first start"). |

### Server options

| Group | Option | Meaning |
|---|---|---|
| Basics | `--data <DIR>` | Data folder (Windows default `%ProgramData%\Vesper`) |
| | `--listen <ADDR>` | Control API address [0.0.0.0:5555] |
| | `--log-file <FILE>` | Log to a file (previous run kept as `.old`) |
| | `--ui-dir <DIR>` | Built Oriel web UI served at `http://<server>:5555/` |
| Security and network | `--no-trust-localhost` | Programs on this machine must pair too |
| | `--no-mdns` | Don't advertise the server on the network |
| | `--no-site-manager` | Never run a Site Manager here (testing) |
| | `--site-api-port <PORT>` | The Site Manager's HTTPS port [29202] |
| | `--idn-node host\|client-only` | Whether this server may host the machine's IDN Node [host] |
| | `--codex-channel-port <PORT>` | Fixed port for the box-to-Codex link, UDP and TCP (TCP: the fallback where UDP is blocked; firewalls between buildings) |
| | `--update-key <FILE>` | Extra update-signing public key (repeatable) |
| Outputs | `--displays auto\|kms\|window\|none` | How monitors and projectors are driven [auto] |
| | `--no-displays` | Same as `--displays none` |
| | `--no-bindings` | Ignore the machine's saved output bindings |
| | `--idn-prefix <TEXT>` | Also send every screen as an IDN source named "<prefix> <screen>" |
| | `--audio-device <NAME>` | Audio output device |
| | `--png-dir <DIR>`, `--png-every <N>` | Write PNG snapshots of every screen (testing) |
| | `--preview <SCREEN>` | Open an ffplay preview window (testing) |
| Rendering and media | `--software` | Software renderer |
| | `--software-decode` | Decode video in software (no VA-API) |
| | `--fonts <DIR>` | Extra fonts (repeatable) |
| | `--scripture-dir <DIR>` | Bundled Bible translations |
| | `--soffice <FILE>` | LibreOffice for PowerPoint slide pictures |
| | `--no-slide-pictures` | PowerPoint imports make no slide pictures |
| | `--media-workers <N>` | Media probing / thumbnail threads [1] |
| | `--no-media-prep` | Don't prepare new media automatically |
| Limits | `--max-upload-gib <GIB>` | Largest Codex media upload [64] |
| | `--codex-cache-gib <GIB>` | A show box's media cache cap [32] |
| | `--backup-interval-hours <H>` | Settings snapshot interval [24] |

---

## Vesper Mosaic: `vesper-mosaic-display`

A display box: screens driven by the site, no operator UI.

### Commands

| Command | What it does |
|---|---|
| `vesper-mosaic-display [run]` | Runs the box (the service). |
| `vesper-mosaic-display join <CODE> [--site <HOST>] [--wait <SECONDS>]` | Joins the site with a site join code. Exit codes: 0 joined, 2 bad input or several sites found, 3 can't from here, 4 waiting for approval, 5 refused, 6 no answer in time, 7 the running service can't join, 1 anything else. |
| `vesper-mosaic-display leave` | Leaves the site (or cancels a waiting join), with the box's service stopped. |
| `vesper-mosaic-display forget <NAME>` | Forgets a site the box remembers but isn't active in (one that removed the box, or one it no longer serves; NAME: the site's name, slot or id, as the box's diagnostics list them), with the box's service stopped. Its certificates and settings on the box are deleted; the site isn't told. The active site is refused: leave it, or switch to another remembered site, first. Exit codes: 0 forgotten, 2 no remembered site by that name (or several), 3 can't from here (the service runs, or another program runs the IDN Node), 5 the active site, 1 anything else (the Node couldn't forget it). |

### Options (all commands)

| Option | Meaning |
|---|---|
| `--state <DIR>` | State folder (screens, IDN Node state, certificates) |
| `--displays auto\|kms\|window\|none` | How screens are driven [auto] |
| `--idn-node host\|client-only` | Whether it may host the machine's IDN Node [host] |
| `--machine-id <ID>` | The machine ID [the Launcher's; also `VESPER_MACHINE_ID`] |
| `--https-port <PORT>`, `--loopback-port <PORT>` | Its network and local ports |
| `--log-file <FILE>` | Log to a file |

---

## Vesper Oriel: `oriel`

Oriel is a desktop app with no commands. It takes one kind of argument, a link:

| Argument | What it does |
|---|---|
| `vesper-oriel://<page>?server=<host:port>` | Opens Oriel on that page (`library`, `screens`, …) at that server; `open` only brings it to the front. A second start hands the link to the running Oriel. |

## Vesper Site Manager: `vesper-site-manager`

A desktop app with no commands. It takes one kind of argument, a link:

| Argument | What it does |
|---|---|
| `vesper-site-manager://open?server=<host:port>` | Opens Site Manager at that server (the Launcher's "Site settings" uses this). `devices`, `backups`… instead of `open` name a page. A second start hands the link to the running app. |

## Vesper Launcher tray

No command line. It reads `VESPER_LAUNCHER_API` (default `127.0.0.1:5556`) to find the Launcher
service.

---

## Developer tools (not shipped to churches)

| Command | What it does |
|---|---|
| `pp-import <backup-dir> <out-dir> [--check] [--link-themes]` | Converts a ProPresenter 7 data folder into Vesper documents and an import report. Never writes into the backup or copies media. |
| `pp-inspect scan <backup-dir>` | Decodes every known ProPresenter file and reports schema coverage. |
| `pp-inspect dump <file> [message-type]` | Prints one ProPresenter file as JSON. |
| `vesper-scripture-convert --kind vpl\|tsv --input <file> --out <dir> --id <ID> --name "…" --license "…" [...]` | Turns a public-domain Bible text into Vesper's translation format. |
| `vesper-soak [--duration 10m] [--screens 1] [--size 1280x720] [--server <bin>] …` | Runs a simulated Sunday against a server on a loop and records what happens. |

---

## Proposed (to discuss, not built)

None at the moment.

_Owner's additions:_

