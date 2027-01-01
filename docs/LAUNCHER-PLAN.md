# Vesper Launcher: plan (G10)

Requirements: `docs/PRODUCTS.md` "Vesper Launcher". Packaging today: `docs/PACKAGING.md`.
Round 1 (this plan's first stage, 2026-11-25) builds the service, its API, the site's update
channel and Vesper Site Manager ▸ Devices. Round 2 (batch 14) adds per-machine Launcher keys (the join
round), the first-run wizard, the tray app and the Launcher in the Linux package. Round 3
(batch 15): the bundled IDN Node, roles that act, the diagnostics page, the Launcher's
self-update, the headless join and the rest of the packaging ([below](#round-3)).

## Architecture

One **Launcher service per machine** (`crates/vesper-launcher`, binary `vesper-launcher`), always
running, plus a **tray/window UI** (a small Tauri app, round 2) that only talks to the
service's local API. Servers have no tray: the same service reports to the site, and Oriel's
**Vesper Site Manager ▸ Devices** shows every machine (the "headless mode" of `PRODUCTS.md`).

```
 owner ──signed package──▶ Oriel ──upload──▶ site's Vesper server (update channel)
                                                 ▲ report + actions   │ packages
                                                 │ (every 30 s)        ▼
                     tray UI ──local API──▶ Launcher service ──installs, health-checks──▶ products
```

- **Local API** on `127.0.0.1:5556` only (loopback; a request from another address or whose
  `Host` isn't a loopback name is refused, against DNS rebinding): status, products, update,
  roll back, logs. Same-machine programs are trusted, as with the Vesper server's
  `trust_localhost`, but not a web page open in a browser there: a request carrying `Origin`,
  `Referer` or a `Sec-Fetch-Site` other than `none` is refused, and a `POST` needs a JSON body
  (or the signed package's header), which a page can't send without a CORS preflight.
- **Reporting is a pull** from the Launcher: it `PUT`s its report (machine, roles, products,
  versions, health) to the site's server and gets back the actions queued for it (update to a
  version, roll back). No inbound port on the machine, nothing to traverse NAT, and an offline
  machine simply picks its actions up when it is back.
- It is its own crate and binary (not a module of the Vesper server) because it must outlive the
  products it restarts and replaces, and it runs on machines without a Vesper server (an Oriel
  control PC, later a Cantor mixer). It shares `protocol` types with the server.

## Update channel and signing

- **Where updates come from:** the site's Vesper server (the Site Manager box) is the channel,
  LAN-only. An admin uploads signed packages in Vesper Site Manager ▸ Devices, the server keeps them in
  `<data>/updates/`, lists them by product, platform and version, and serves the files to the
  site's Launchers. Since the GitHub releases (2026-11-27, [below](#releases-from-github)) the
  server also brings Vesper's signed releases from GitHub into the channel by itself, and a
  Launcher without a church server checks GitHub directly; an admin's upload still works the
  same (a site without internet, a USB stick).
- **Signing (recommended): Ed25519 in minisign's format.** The owner generates the key pair once
  with `minisign -G` on their own machine; **the private key never enters the repository or the
  build machine** (keep it offline, with a backup). Releases are signed with
  `minisign -S -m <package> -t "vesper-package product=vesper version=0.2.0 platform=linux-x86_64"`.
  The signature is over the package's BLAKE2b-512 hash (minisign's default prehashed mode), and
  the *trusted comment* carries the product, version and platform, so they are signed too: a
  renamed or relabelled package fails verification.
- **Public keys:** compiled into the Launcher (`vesper_launcher::sign::RELEASE_KEYS`, from
  `packaging/keys/`): the **automation key** A05D75D53CB6819A signs every release (the release
  automation on the build machine holds its private key, outside the repository; owner's
  decision 2026-11-26), and the **owner's key** FB82D64871794689 (generated on the owner's
  machine, kept offline) signs only a release that replaces the automation key. More keys are read
  from an admin-only folder
  (`/etc/vesper/update-keys/*.pub`, `%ProgramData%\Vesper\update-keys\*.pub`) that the installers
  fill. Key rotation: a release signed with the old key ships the new public key. The Vesper
  server checks uploads with the same keys (`--update-key`), so a bad package is refused at
  upload, but **the Launcher is the gate**: it verifies again before installing.

## Install, update and rollback

| | Linux (Ubuntu LTS) | Windows | Portable / dev / tests |
|---|---|---|---|
| Package | the existing `.deb` | the existing NSIS `setup.exe` | one executable |
| Launcher runs as | root, `vesper-launcher.service` | SYSTEM, scheduled task "Vesper Launcher" | the user |
| Install | `apt-get install ./<pkg>.deb` (dependencies from the repositories; postinst restarts the enabled unit) | `setup.exe /S` (options kept from the registry) | versioned folder, Launcher-supervised process |
| Restart on crash | systemd (`Restart=`), counted via `NRestarts` | the task's one-minute trigger | the Launcher, back-off 1 s → 60 s |
| Kept | `/var/lib/vesper-launcher/packages/<product>/<version>/` | `%ProgramData%\Vesper Launcher\packages\…` | the same, under its state folder |

An update: verify signature and trusted comment (product, platform) → store → install → wait for
**health** (the product's `GET /api/v1/server` answers 200 with the new version within 60 s) →
done, and older packages beyond the previous one are pruned. If health fails, the Launcher
**reinstalls the previous version automatically** (apt with `--allow-downgrades`, the previous setup.exe,
the previous folder) and waits for it to be healthy again; the outcome (`installed`,
`rolledBack` with the reason, `failed`) is reported. "Roll back" by hand does the same with the
kept previous version (for the Launcher itself, through its self-update helper, as an update). The update in progress (`from`, `to`) is saved in the manifest before the
installer runs and cleared with the outcome: a Launcher stopped in between (a restart, a power
cut during the health wait) finds it at its next start, checks the new version again and keeps
it or puts the one before back, so the manifest never names a version that isn't installed.
A `.deb` install the stopped Launcher started may still be running then (`KillMode=process`):
the Launcher waits for dpkg's lock (any install it runs does, up to 15 minutes) and only
checks a new version dpkg already installed instead of installing it again. A product
installed outside the Launcher (apt, the Windows installer) is adopted: dpkg's installed
version for a `.deb`, else the version its health check reports (also over a version the
Launcher installed; never one differing only by a packaging revision, `0.2.0` = `0.2.0-1`); an
update to the same or an
older version is refused, and its package is downloaded from the channel (or found in apt's
cache) so a failed first update can go back to it; without one, the outcome says so. A
product that was running and goes down shows `starting` for the health timeout (systemd or the
Launcher restarting it), then `failed`. Data folders are never touched; a release that migrates data must keep
reading its previous format for one release (the server's existing rule for documents).

## Roles

A machine's roles are which Vesper modules and products run there: **presentation server**
(`vesper.service`; or `vesper-display.service` when the server drives screens on its own
monitors), **display box** (Mosaic, owner's option A, `docs/MOSAIC-PLAN.md`: the box runs the
**IDN Node with its display service** (`apps.display` on), managed by the site's Vesper server;
**no Vesper server** is installed there), **Site Manager + Codex** (modules of the server, on the
site's server), and later **mixer** (Cantor), **switcher**, **intercom station**. Round 1 reports
the configured roles; round 2's wizard records the roles chosen; round 3 acts on them
([Round 3](#round-3)).

### Roles and products (L2a, 2026-11-29)

Owner's design (the Launcher's setup, window and tray). A PC has one **role**: **Both on this
PC** (the server and Oriel), **Operator station** (Oriel), **Server**, **Display box** (Linux
and Windows: Vesper Mosaic, on Windows in its logon task); greyed for later: Audio mixer, Video
switcher, Intercom station. Each role ticks its default products; the person may tick or untick
any of **Oriel**, **Vesper server**, **Codex**, **Mosaic** (`crates/vesper-launcher/src/machine.rs`).
Refused: Mosaic with the server (a display box runs no server), Codex without the
server. The setup offers the library choices `here` and `site` only (owner, 2026-11-29); the
model still takes `none` and `copy`, which are only recorded.

- **Codex is not a download**: it is the server's library, kept here or not. A new site keeps it
  here (`library: here`, or `none`: on another server); a server joining an existing site uses
  the site's (`site`), optionally keeping a copy here (`copy`). The Launcher records the choice
  (the `library` step); the server already keeps the library while it runs its own site and
  uses the site's when it joins one. `none` and `copy` have no server setting yet.
- **Installs** come from the site's update channel when the PC reaches the site's server, else
  Vesper's releases on GitHub (signed and verified as every update), or only one of them, or
  only the signed packages a person gave the Launcher (`source`: `auto`, `site`, `internet`,
  `file`; "From a USB stick or a downloaded file": each installer and its `.minisig`, uploaded
  with `POST /launcher/v1/packages`). No offline bundle.
- **Downloads resume**: a download that stops (the connection dropped, Cancel) is kept in the
  state folder's `downloads/` and the next try asks only for the rest (`Range`); a refused one is
  removed. Each product's progress, a failure in plain words and its details, and the attempt
  are in `GET /launcher/v1/machine/run`. A failed run is tried again every minute and at once
  with retry; a cancelled one waits for the person.
- **The setup is a first-run helper** (owner, 2026-11-29): its questions ("Which Vesper server
  will this PC use?", "Will someone run services from this PC?") give the role, and the role only
  suggests what to install. There is no "change what this PC does": after the first run,
  products are added and removed one by one (Products ▸ Add or remove products; the PC keeps
  its role and its site). A PC that should run something else drops what it no longer needs
  (Oriel uninstalled, the server stays), and a PC whose site's server moved leaves the site and
  joins again.
- **Adding and removing products**: `POST /launcher/v1/machine/review` says what is kept,
  installed and removed before anything happens; removing the server needs `confirm: true`. The steps
  (`roles.rs`, `plan_machine`): services stopped, products removed (the server's library and
  settings copied first into the Launcher's `backups/`, without its caches and media, which stay
  in its data folder: apt remove doesn't purge, the Windows uninstaller keeps
  `%ProgramData%\Vesper`; it runs in place, `uninstall.exe /S _?=<folder>`, so the step waits
  for it and sees its exit code), products installed, services started, then a server's site.
  The PC keeps its place in the site (its Launcher key stays).
- **Site step** (Server, Both): a new site (the Launcher joins its own server with that server's
  pairing code, read from `GET /api/v1/pairing/code` on this PC) or join an existing one as
  another server (`POST /api/v1/site/join {server, code?}` on the local server, waiting for the
  site's approval; then the Launcher joins through its own server). Operator stations and
  display boxes join with `POST /launcher/v1/setup/join` (ask, or a 6-digit code; host only:
  discovery is always 5959); a display box may finish on the TV (`{onTv: true}`).
- **Migration**: a machine set up by an earlier Launcher (`roles` `presentation` / `display`)
  shows the matching role (`both` with Oriel installed, else `server`; `display`) with
  `roleChosen: false`; nothing is installed or removed until someone adds or removes a product,
  and the setup doesn't open by itself there: it just sees its products.
- The API (routes and JSON shapes) is in `crates/vesper-launcher/src/api.rs`.

### Apps on a server (2026-12-27)

- **An app never fails a server's setup.** Oriel, Site Manager, Transept or Cantor | Live that can't
  be had or installed is left out: the setup ends done, with a note naming it (the install page, the
  Launcher's Products tab, `vesper-launcher status`), and the Launcher tries again every hour and
  when it starts. **Those tries never install in the middle of a service**: they download the app at
  any hour, and install it by themselves only between 2:00 and 3:00 at night (this PC's time, once a
  night: the rule of `nightly` updates, whatever Settings ▸ Updates says; from the downloaded
  package when nothing can be reached then). It is installed at once when a person asks (the setup's
  choice, Add or remove products, More apps, Carry on, or **Install now** on the app's own card,
  which asks first while a service or a recording is on at the server on this PC) and while the first setup is open. (A PC that
  had its server before the Launcher's setup has no first setup: there it is over once something is
  chosen.) Adding or uninstalling another app isn't asking. A step the server itself needs fails the
  run as before. On a PC without the server (an operator station) a missing Oriel still fails the
  setup.
- **Site Manager needs a desktop.** The roles with the server tick it only on a PC with one:
  Windows always; Linux when `/etc/systemd/system/display-manager.service` leads to a unit (gdm,
  lightdm, sddm and greetd make that link when enabled; Ubuntu Server has none, though its
  default target is `graphical.target` too). Without one the setup's last page and the command
  line say the address of the same pages for a browser, `http://<server>:5555/admin/`. It can
  still be ticked by hand, and one that is installed is never removed for want of a desktop.
- **A server set up before it** gets it as updates are installed (Settings ▸ Updates): at
  night, or as soon as found; with "ask" (the default), or when the site manages the PC's
  updates, only when someone adds it.

## Health

Each report carries: products with version, previous version, state (running, stopped,
starting, updating, rolling back, failed), restarts, the last update's outcome; and the machine's
CPUs and load, memory, disk of the data folder, GPUs (Linux: `/sys/class/drm`). Oriel shows
machines that stopped reporting for 90 s as offline.

## The join round: per-machine Launcher keys (round 2)

A Launcher joins the site by **pairing with the site's server**, the same pairing Oriel uses
(`POST /api/v1/pair`, with `launcher: <machineId>`): with the server's pairing code it pairs at
once; without one the pairing waits for an admin's approval in Vesper Site Manager ▸ Devices, where it
is named `Vesper Launcher – <machine name>`. What it gets is not a client's key but **its
machine's Launcher key** (`crates/vesper-site/src/launchers.rs`):

- **From IDN:** a named site API key with its own audience, `app:vesper-launcher` (IDN's
  per-program audience, `app:<name>`), scope `control`, made by the Site Manager (in its audit)
  and revocable in Vesper Site Manager ▸ Devices like any key. The server's other routes take only
  `app:vesper` keys, so a Launcher key controls nothing there.
- **Here:** IDN has no binding of a key to the machine that holds it (a token's `aud.machine` is
  the machine it may be *used on*), and a Launcher isn't an IDN device (it may run where no
  Vesper server is, an Oriel PC), so the site's server binds **key ID → machine ID** when it
  makes the key (`site.json`, `launcherKeys`). A key reaches only the package list and files
  and `PUT /updates/launchers/{its machine}`: a report as another machine is `403`, so it can
  neither report as another machine nor take another machine's queued actions. A machine that
  joins again gets a new key and its key from before is revoked; a revoked or deleted key's
  binding is forgotten at the hourly sweep, and a key still unused a day after it was made is
  revoked, as an Oriel pairing's is.
- The round-1 stopgap (reports only from the server machine or an admin's key) stays for
  machines without their own key; admins' keys and the server machine keep working.
- A Launcher pairs at the site's server only (the update channel is there); at another
  machine of the site the pairing is refused with the site's server's address. A damaged
  `site.json` loses the bindings: those machines join again.

The Launcher keeps the site and its key in `site.json` in its state folder (mode 0600) and
reports there from then on; the configuration file's `channel` is used until it joins.

## First-run wizard and the tray app (round 2)

- **The wizard** is part of the Launcher's own page, served by its local API at
  `http://127.0.0.1:5556/` (one HTML file, Oriel's design tokens, no build step). Three steps:
  **role** (presentation server; display box, Mosaic: the IDN Node's display service, recorded
  as a role flag only in round 2; mixer, switcher,
  intercom listed as "later"), **join the site** (the Vesper servers found on the network over
  mDNS, or a name or address; the pairing code, optional), **wait for approval** (until an admin
  approves, or "Cancel"); then "Done". "Not now" skips joining. The choices are kept in
  `setup.json`; the window opens the wizard until it was finished.
- **The window** shows the machine (name, roles), the site (reporting, waiting, or "Join the
  site"), and a card per product: state (running, stopped, starting, updating, failed), version,
  "Update available" with **Update to <version>** (the newest one the site's channel has for
  this machine), **Launch**, **Stop** (a product stopped by hand shows "Stopped", not failed:
  its unit is stopped, or its scheduled task ended and disabled; kept in the manifest, so also
  after the Launcher or the PC restarts, until it is started again or comes up), and **Logs**.
- **Browser rules of the local API, round 2:** the page is same-origin, so its requests (an
  `Origin` or `Referer` of the API's own address, `Sec-Fetch-Site: same-origin`) are answered;
  anything from another origin is still refused, a change still needs a JSON body, the page
  can't be framed.
- **The tray app** (`apps/launcher-tray`, Tauri): a tray icon in the status colour (green all
  good, amber working, red attention: a product failed, the channel can't be reached, the
  join failed, or setting up the machine's role failed; grey the service isn't answering); its
  **flyout** (L2b), a small borderless always-on-top window by the icon showing the service's
  `/tray` page (status, an alert, the apps on this PC, Open / Check for updates / Check this PC /
  Quit the tray icon), hidden when it loses the focus or on Escape (Windows: left-click on the
  icon, above the taskbar; Linux tray icons report no clicks, so a menu item opens it under the
  top bar by the pointer); and a 440×640 window that shows the Launcher's page. It talks only to the local service (`GET
  /launcher/v1/overview` every 2 s, as a program on the machine) and opens the window by itself
  on the first run. Servers have no tray: `curl` against the local API does the same
  (`docs/PACKAGING.md`).

## Round 3

Done in batch 15 (owner: **the IDN Node is bundled with the Launcher**).

- **Bundled IDN Node.** `packaging/idn-node/build.sh linux|windows` builds `idn-node`,
  `idn-session`, `idn` and `idn-display` at the IDN tag Vesper pins (read from
  `crates/audio/Cargo.toml`, checked against `Cargo.lock`'s commit) from a fresh shallow clone of
  the public repository in `packaging/downloads/idn-src-<tag>/`, in its own target folder, two cargo
  runs (IDN's build instructions, so IDN's own `[patch.crates-io]` and `.cargo/config.toml`
  apply). Licences: IDN's MIT/Apache texts, a notice, and a per-crate list from `cargo metadata`
  (`THIRD-PARTY-CRATES.txt`; cargo-about/cargo-deny aren't installed, so the full texts of the
  non-MIT/Apache crates aren't gathered yet). Linux: its own package, `vesper-idn-node`
  (`/usr/lib/vesper-idn-node/`), recommended by `vesper-launcher`; Windows: `idn-node\` in the
  Launcher's installer. Its own package rather than inside the Launcher's: the Launcher's update
  stays small, the Node's version follows IDN's releases, and a machine that never needs the Node
  (an Oriel PC) can leave it out.
- **Roles act** (`crates/vesper-launcher/src/roles.rs`). Only roles chosen in the wizard (or
  `PUT /launcher/v1/setup`, `vesper-launcher join --role`) are acted on, never the
  configuration's default, so an admin's own unit setup is left alone until someone picks a
  role. **Presentation server:** the server's unit enabled and started (`vesper.service`, or
  `vesper-display.service` when that one is enabled; Windows: the "Vesper" task). **Display box:**
  the server stopped and disabled; `idn-node install`; a join code the site's server makes for
  this machine (`POST /api/v1/updates/launchers/{machineId}/join-code`, with the machine's own
  Launcher key; the server runs `SiteCommand::JoinCode` as the site's admin, in the Site
  Manager's audit as `Vesper Launcher – <machine>`; one waiting code per machine) and `idn-node
  set server=<site's server>`, `idn-node join CODE`, so the volunteer types the server's pairing
  code once; then `idn-node set apps-display=on` and `apps-display-boot=on` on Linux (the
  headless KMS display service from boot, no desktop: it needs both, as Mosaic sets them) or
  `apps-display=on` on Windows, with a note that the PC must sign in
  automatically. Taken away, a role is undone: display service off (both settings off on
  Linux), `idn-node uninstall` when the Launcher installed it (the Node's state stays), the
  server's unit disabled. Each step is
  recorded in `roles.json` as it succeeds; a run that failed (no site yet, the server
  unreachable) is tried again a minute later, and at once when the machine joins the site. A
  role leaves `applied` as soon as its undo begins, and a Node service the Launcher installed is
  removed whenever the display role isn't wanted, so a run that stopped partway is set right when
  the roles change back. A failed `idn-node join` never shows its code (`join ******`). The
  window shows the steps. *(The IDN Node steps are gone since lane N1, 2026-11-29: the display
  box role sets up Vesper Mosaic, `mosaicInstall`, `mosaicOn`, `mosaicJoin`, undone by
  `mosaicOff`; no box was ever set up with the Node.)*

  **Since 0.2.0 (lane D4)** the display box role sets up **Vesper Mosaic** on every
  Linux machine except a display box an earlier Launcher set up with the IDN Node an earlier
  release installed (that one keeps the steps above until it is migrated,
  `docs/MOSAIC-DISPLAY-PLAN.md` §7; a leftover `idn-node` alone, as the 0.1.x Launcher's
  `Recommends` left on most machines, doesn't count): the server stopped and disabled;
  `mosaicInstall` (the newest `vesper-mosaic-display` for the machine's platform in the site's
  channel, else on GitHub, installed as "Add app" installs a product: verified, health-checked
  on `http://127.0.0.1:5558/api/v1/box`, rolled back on a failed check; the package doesn't start
  its service, so the Launcher enables and starts it after every install while the role has it);
  `mosaicOn` (a drop-in `/etc/systemd/system/vesper-mosaic-display.service.d/vesper-launcher.conf`
  hands the service the Launcher's machine ID as `VESPER_MACHINE_ID`, since the Launcher's state
  folder isn't readable by the service's user; then `systemctl enable --now`); `mosaicJoin` (a
  code from `POST /api/v1/updates/launchers/{machineId}/join-code` (the old `idn-join` path is
  gone), handed over with `vesper-mosaic-display --idn-node
  client-only join CODE --site HOST`, HOST being the Launcher's own site server (bug run 10:
  never left to the box's old address or a site search), tried again while the service's Node
  starts but not when the box says it is another IDN Node's client (its `GET state` warning:
  the step says to remove that Node); done once the box's
  `GET box` reports a fingerprint, else a clear error after `mosaicJoinWaitSecs`, 90 s; a box
  already in a site is left alone). Started before the join, so the join never hosts a Node as
  root in the service's state folder. A service already running when the machine ID's drop-in
  is written or changed is restarted, so it reports the Launcher's machine ID (bug run 10). Undone with `mosaicOff`: the service stopped and disabled,
  the package and the box's site membership kept. On Windows (lane D11) the same steps install
  the box's NSIS installer, write the machine ID into the box's state folder
  (`launcher\launcher-machine-id`, a subfolder only SYSTEM writes) and enable and run its logon task "Vesper Mosaic Display" (`mosaicOff`
  ends and disables it); the role's note asks for the automatic sign-in.
- **Updates managed by Vesper** (lane I, owner decision (a) 2026-11-26; IDN Beta14). Vesper
  owns IDN Node updates where its Node is installed: the IDN Node is updated with Vesper's
  packages through Vesper's update channel, never by the site's Site Manager. Linux (bug run 7,
  H04-2 / R3-2): `vesper-idn-node` is one of the Launcher's products
  (`launcher.d/vesper-idn-node.json`, shipped by `vesper-launcher`), a *package of programs*
  (`"healthUrl": ""`: up while dpkg has it installed, healthy once dpkg has the new version, no
  Launch or Stop, kind `package` in the window), so a newer signed `vesper-idn-node` package in
  Vesper Site Manager ▸ Devices is installed by the Launcher like the server's (the smoke test does it through
  the local API). Windows: the Node is part of the Launcher's installer, updated with the
  Launcher's self-update. The package ships the marker `idn-updates-managed-by` (first line `Vesper`) beside
  `idn-node` in `/usr/lib/vesper-idn-node/` (a package file: removed with the package; Windows:
  the Launcher's installer puts it in `idn-node\`, its uninstaller removes the folder). The Node
  reports `<update managed_by="Vesper" managed_by_source="package"/>`; the Site Manager leaves the
  machine out of `POST update`, and the machine refuses an offer or a rollback. Oriel shows
  "Updates managed by Vesper" in Vesper Site Manager ▸ Devices (under the IDN version) and on a display box's
  panel in Oriel ▸ Screens (`SiteDevice.updateManagedBy`, `MosaicBox.updateManagedBy`). At every
  check (`idn_node.rs`) the Launcher puts the marker back when it is missing, names another
  product or isn't text, with a warning in its log and on the diagnostics page ("IDN Node" row:
  how this Node is updated, flagged while the marker can't be written or the Node's service runs
  another program as of the last check, gone when there is no bundled Node). **Guard**:
  when the Launcher installed the system's IDN Node service (the display box role) and the
  service runs another program than the bundled `idn-node` (another IDN install replaced it), the
  Launcher runs the bundled `idn-node install` again (at most every 10 minutes, never during a
  role run) and warns: remove the other IDN Node package (Windows: the other IDN Media install)
  from the display box. Linux reads the program from the service's unit
  (`/etc/systemd/system/idn-node.service`, its `ExecStart`); Windows from the service manager
  (the service `idn-node`'s image path through `QueryServiceConfigW`, so a path in any language
  reads right; quoted or not), compared as Windows compares paths (any case, either slash).
  `idn-node.exe install` points an existing service at this copy and restarts it (IDN's README),
  the same step the display box role runs. The parsing and the decision are pure functions with
  unit tests (`idn_node.rs`); the Windows reading is cross-clippied only, not run on a real PC.
  *(The marker check, the guard, `idn_node.rs` and the diagnostics "IDN Node" row are gone since
  lane N1, 2026-11-29, as is `MosaicBox.updateManagedBy`. IDN v0.4.0-Beta39 removed the marker
  and `update.managed_by`: a machine's carrier is the application that hosts or installed its
  Node, and `SiteDevice.updateManagedBy` now says which, shown as "Carried by Vesper".)*
- **Diagnostics** (`GET /launcher/v1/diagnostics`, the window's footer and the tray's
  "Diagnostics"): IDN's network checks from its doctor library (IDN Beta24; formerly the bundled
  `idn doctor` parsed), each group with a sentence on what it checks, problems first with IDN's
  explanation and fix, a headline in plain words, the Launcher's and the
  products' status, the role run, the site and the disk, and "Copy report" (keys, tokens,
  passphrases and long key-like strings redacted). A Node the server or Vesper Mosaic
  should host but couldn't start (as their loopback `GET site` / `GET state` say) is a failed
  check with their reasons, not "not used by this machine" (bug run 10).
- **Self-update.** The Launcher is a product of its own (`"self": true`, health
  `GET /launcher/v1/version`). Its update goes through a helper (`selfupdate.rs`): a copy of the
  running Launcher started outside its service (Linux: `systemd-run`; Windows: the one-time task
  "Vesper Launcher Update" as SYSTEM) that installs the package, restarts the Launcher
  (`systemctl restart`; Windows: the installer ends and starts the task), waits for the new
  version's health, and otherwise installs the kept package again. The Launcher that starts
  finds its update under way in the manifest and records the helper's outcome
  (`self-update/result.json`). The package's postinst still never restarts the Launcher itself.
  The helper writes `self-update/started` first and logs to `self-update/helper.log`. Until it
  restarts the Launcher, the Launcher shows its own product `updating` (Oriel and the window
  see the update under way); a helper that never starts within two minutes, or doesn't restart
  it in time (dpkg's lock wait, twice the health timeout and ten minutes), is recorded as a
  failed update with why, and the update can be started again. *(Bug, 0.5.6 → 0.5.7 started
  from Oriel on a Windows laptop: the helper's task was made with `schtasks /Create … /TR`,
  whose tasks start only on AC power, and run with a plain `/Run`, which "attempts" it and
  says it succeeded; the Launcher then showed itself `running` on 0.5.6 with no outcome, and
  the update stayed marked under way. The task is now made from Task Scheduler XML, battery
  allowed, never stopped for it, no time limit, and run with `/Run /I`.)*
- **Packaging.** Linux: `vesper` (server, depends on `vesper-launcher`), `vesper-launcher` (alone:
  a display box or a control PC; on a desktop its tray too, autostart at log-in via
  `/etc/xdg/autostart`, its libraries recommended; until 0.2.0 the tray was its own
  `vesper-launcher-tray` package), `vesper-idn-node` (retired in 0.2.0). Products come from `/etc/vesper/launcher.json` (the
  Launcher itself) and `/etc/vesper/launcher.d/*.json` (the server's package adds
  `vesper.json`). Windows: `vesper-launcher-<version>-setup.exe` (`packaging/windows/
  build-launcher.sh`): the Launcher, the tray (HKLM `Run`), the IDN programs (firewall rules), the
  task "Vesper Launcher" (SYSTEM, at boot, every minute); the server's installer adds
  `launcher.d\vesper.json`.
- **Headless join:** `vesper-launcher join [CODE] [--server HOST] [--role display|presentation]
  [--no-wait]`, through the running service's local API; without `--server`, the only Vesper
  server found on the network. `vesper-launcher leave`, `status` and `site info` go through the
  same API (`docs/CLI.md`).

## Releases from GitHub

Owner decisions 2026-11-27: releases live on `github.com/ADC-Industries/Vesper`, one release line
per product told apart by the tag prefix (`server-v`, `oriel-v`, `launcher-v`, `idn-node-v`;
stable = a normal release, beta = a GitHub pre-release), every asset signed with the automation
key. `scripts/release.sh` makes them (`docs/PACKAGING.md`, "Releases"). The shared checker is
`crates/vesper-releases` (`github`; `sign` and `package` moved there from the Launcher, which
re-exports them): the unauthenticated GitHub API with the last list's ETag, a rate limit
remembered until it ends, "offline" told apart, the channel and tag-prefix filter, the
release's `manifest.json` to find a product's package for a platform (only a hint: nothing in it
is trusted), and the download of the package and its `.minisig` into a staging folder with size
limits, verified with the trusted keys; the trusted comment must name the product, the
release's version (`0.3.8~beta18` is `idn-node-v0.3.8-beta18`'s) and the platform, or the
package is refused and removed.

- **The church server** (`crates/vesper-server/src/releases.rs`) checks every 6 hours by
  default (failures back off from 5 minutes, at most to the interval), for each product and
  platform the site has (its Launchers' reports, the server itself, what "Add app" asked for):
  the newest release in the channel the channel doesn't have yet comes in as if an admin
  uploaded it, with "from GitHub" as its source; per product and platform, the one brought in
  last, the newest one older than it and any newer ones (betas, after going back to stable) are
  kept. The release list is read page by page (up to 1,000 releases); a release without a
  usable `manifest.json` is skipped. A check under way stops when the server stops. Vesper Site Manager ▸ Devices shows the last check, the error, the next check, what came in,
  and the settings (on/off, stable/beta, how often, the repository; admins). Installing stays an
  admin's action (or the install window), with the Launcher's rules and rollback. Errors are
  logged once per kind, not at every try.
- **The Launcher directly** (`crates/vesper-launcher/src/github.rs`): with no church server (not
  joined, no channel configured, or no report reached the site's server for a day,
  `github.directAfterSecs`), it checks GitHub itself every 6 hours for its own products; a newer
  version shows as "Update available" in its window, and the update downloads and verifies the
  package exactly as a channel package would be, then installs with the same rules. An update
  or install the channel can't serve (no channel, the channel doesn't have it, the server
  can't be reached) is fetched from GitHub when checking is on; a package refused for its
  signature is never fetched elsewhere. Configuration: `"github": {"enabled", "repository",
  "channel", "intervalHours", "api", "directAfterSecs"}` in `launcher.json` (all optional).
- **"Add app".** The catalogue (`GET /api/v1/updates/catalogue`, the Launcher's `GET
  /launcher/v1/catalogue`): per product and platform the newest stable version with a package
  for that platform, a newer beta, and where it comes from (the site's channel, GitHub); for a
  machine, its platform's entries, so a version is only offered where it has a package
  (without a machine, the server lists one entry per product for every platform). A version
  in the channel is shown and queued as its package is signed (`0.3.8~beta23` for the tag's
  `0.3.8-beta23`: one rule, `package::same_version`). A machine is offered only what it can
  run and doesn't have: a package for its platform, not the Launcher or its tray (they come with
  the Launcher), no Vesper server on a display box, and what the Launcher knows how to install
  there (`github::template`: the server as `.deb` or NSIS, the bundled IDN Node and Oriel as
  `.deb` packages of programs; Oriel's Windows installer now installs per machine, but the
  Launcher can't yet tell which version of a Windows program without a health check is
  installed, so it doesn't offer Oriel on Windows: it is installed by hand there). In the Launcher's window: Add app → pick → it
  downloads (the church server if it has the package, else GitHub), verifies, installs, and
  manages the product from then on (`added-products.json` in its state folder; a product whose
  first install failed is forgotten again). In Oriel: "Add app to <machine>…" queues an
  `install` action for the machine's Launcher (refused for a Launcher older than 0.1.1, which
  can't read it; one per product, a newer request replacing the older); a version only GitHub
  has is brought into the channel at once, and the install is given to the Launcher once the
  package is there (after 30 minutes at most, when the Launcher tries GitHub itself). A second
  install of a product already added is nothing to do, not a failed update.

Packages are installed with apt (`apt-get install ./<pkg>.deb`, non-interactive, never removing
a package), so adding the Vesper server to a machine without FFmpeg's libraries brings them from
the repositories; offline, it fails with apt's reason (trimmed to its errors and the unmet
dependency) and the previous version is put back. Not covered here: the first real release (the owner decides when) and a real download from github.com.

## Settings, the next PC's codes and the check code (L3, L4)

- **Name for this PC**: typed in the setup (the site & library step, the join step) or in
  This PC (`PUT /launcher/v1/setup {machineName}`: 1 to 60 characters, no control characters;
  `null`: the computer's name again). Kept in `setup.json`; reports and join requests carry it.
- **Settings** (`GET`/`PUT /launcher/v1/settings`, `settings.json` in the state folder; also in
  `Overview.settings`; This PC ▸ Settings):
  - `autoRestart` (on by default): a product **the Launcher runs itself** (a folder install,
    its supervisor) is started again when it stops by itself. A product the computer runs as a
    service (a `.deb`'s systemd unit, the Windows installer's scheduled task) is restarted by
    that service's own policy, whatever this says; the window says so under the checkbox.
  - `updates`: `ask` (the default: someone presses Update, or Oriel sends it), `nightly`
    (between 2:00 and 3:00, this PC's time, once a night) or `asSoon`. Each version is tried by
    itself once; one that fails is left for a person.
  - `trayAtLogin` (on by default): the tray icon starts at sign-in. Its autostart entry stays
    installed; started from there (`--autostart`) the tray asks the Launcher and quits when
    this is off.
- **Local control of updates** (the site's setting, Vesper Site Manager ▸ Devices ▸ Starting updates,
  on by default; `crates/vesper-launcher/src/local.rs`): on, a person at the PC starts updates
  here (each card's Update, Update everything, Go back) and `updates` above applies. Off, the
  window hides them and says in one sentence that the site manages this PC's updates, This PC's
  "Install updates" is shown disabled with the same sentence and isn't acted on, and the local
  API refuses an update or a rollback (`403 managedBySite`); Oriel's queued updates (and an
  admin's update the site's server passes on to its own machine) still run. The Launcher hears
  the setting with the answer to each report (`LauncherActions.localControl`) and keeps it in
  `site-updates.json` with the server that said it. A PC in no site is always under local
  control.
- **Open** (each installed app with a window: Oriel, Site Manager, Transept, Cantor | Live): the window's card
  (in the tray app's window) and the flyout's row ask the tray app (`/tray/do/launch?p=`), which
  starts the program the overview names (`Overview.programs`, from `system.programs`: Linux
  `/usr/bin/<program>`, Windows `%ProgramFiles%\<app>\<program>.exe`) in the person's session;
  the apps are single-instance, so one already open comes to the front. The tray app says how it
  went (`POST /launcher/v1/products/{product}/opened`); a failure shows as a sentence on the row.
  Disabled, with why, while the app is being updated. A browser on the Launcher's page has no tray
  app: no Open there.
- **An app open during its update** (Windows; `crates/vesper-launcher/src/waiting.rs`): Tauri's
  silent installer can't replace the program of an app open in someone's session (it asks
  Windows' Restart Manager to end it, which can't from the Launcher's session, and gives up). So
  before an app's installer runs the Launcher looks for its programs (by its folder). Open in a
  session with the tray app: the update waits (`needsClose`, "Vesper Oriel is open on <PC>. Close
  it to update." in the window and Vesper Site Manager ▸ Devices) and the PC asks "Vesper Oriel is open. Close it
  and update now?" (Close and update / Later): Oriel in its own window, the other apps in the
  Launcher's window, which the tray app brings to the front. Close and update: the app is asked to
  close (the tray sends its windows the close message; Oriel closes itself), what is left is ended
  after 20 s, the update runs and the tray app opens the app again (also when the update didn't
  work: the version before is still there). Later: still waiting, not asked again until the
  update is started again; closing the app by hand lets it go on (looked for once a minute
  then; otherwise one listing of the programs per check for every waiting app). Removed while it
  waits (Remove, or by hand): the waiting update is dropped, nothing is installed. The tray app
  starts only the program each app's installer puts in place (Program Files\<app>, Linux
  `/usr/bin/<app>`), for Open and for opening it again alike. Open with
  nobody to ask (no tray app in its session): its programs are ended and it is installed. On Linux
  a `.deb` installs under an open app: nothing waits there.
- **Check for updates now** (`POST /launcher/v1/check`): the site's channel and, without a
  church server, GitHub, at once; `429 tooSoon` within a minute; `Overview.lastCheck`.
- **The next PC's codes** (Done, after a new site: "Setting up another computer?"):
  - `GET /launcher/v1/pairing-code`: the server's pairing code on this PC
    (`GET /api/v1/pairing/code`), which an operator station or a display box types when its
    Launcher joins. Asked again once it ran out.
  - Collapsed under it, "Is the next PC another server?": `POST /launcher/v1/site-join-code`
    asks the server on this PC for a **site join code** (`POST /api/v1/site/join-code`), which
    another server types to join the site. Made only when someone opens it or presses New code
    (a new code takes back the one made before), never by itself. **Authorised as the server
    machine:** the Launcher calls the server on loopback, from a program rather than a web page,
    and the server takes such a request as the site's administrator whatever the site's access
    level (as it does for the Launcher's own join and the pairing code). A server started with
    `--no-trust-localhost` refuses it (`401`); the card then says so and points to Vesper
    Site Manager's **New code**. The Launcher's own API answers only programs on this PC.
- **Check code** (L4, replacing L3's code from the machine ID): when a Launcher's pairing waits
  for approval, the site's server makes **6 random digits for that request**
  (`PairPending.checkCode`, the same in every answer while it waits) and lists them with the
  request (`PairingRequest.checkCode`). The Launcher keeps them in its waiting join state
  (`join.checkCode`) and shows them, large in the setup and in the window's waiting alert (which
  stays in view while the products list scrolls); Vesper Site Manager ▸ Devices shows the same
  with the request, "Approve only if that PC shows the same code". L3 showed the machine ID's
  first six characters, which anyone who knows the ID could repeat in a request of their own;
  a request made with another machine's ID now gets a code of its own. A server before 0.3.0
  makes none: the Launcher then shows no code.

## Off-site join (a PC away from the site's network)

An admin makes an **off-site join token** in Vesper Site Manager ▸ Devices (`IDNJ1-…`, one machine
may ask with it, 1–168 hours, needs remote access's public address; always IDN's token that waits,
never a plain one). In the Launcher's join step the token goes where the server's address goes
(pasted, or the text of its QR code); the field says "Off-site join"
(`crates/vesper-launcher/src/offsite.rs`):

- **It only asks.** The Launcher's own IDN Node joins with the token, from any network, at the
  addresses the token carries; the join is a request: no certificate, nothing of the site
  reachable. Refused in plain words: used already, ran out, taken back, the site not reachable
  (remote access, the router or firewall), not a whole token, a pairing code typed as an address
  or typed with the token. A failed join keeps nothing; the token is never logged nor written
  anywhere.
- Vesper Site Manager ▸ Devices lists it as asking to join from off site, marked with the token's name (from
  IDN's `join_waiting` event). A person approves it with a role: IDN admits it and it joins within
  seconds. Denied, its token taken back, or unanswered for an hour (the Launcher keeps asking that
  long), it is refused: the Launcher stops at once with a plain message and keeps nothing. Cancel
  stops asking. A restart while asking takes the request up again.
- **Admitted: onto the link and nothing more**: the site lets such a machine open only its pairing
  service (`vesper.pairing`: `GET /server`, `POST /pair`, `GET`/`DELETE /pair/{id}`); every other
  request is refused before it reaches a route, whatever key it shows. The Launcher pairs over it
  and, approved already, is paired at once with the role chosen (should the site have lost that
  approval, a restart say, it waits under Devices "joined off site with token …" with its check code).
- Paired: the PC's keys as for any PC; its link machine becomes the PC's (`vesper-pc`), its proxy
  opens the Vesper API, and `site.json` names the proxy as the site's server (`viaLink`).
- Not on a PC whose IDN Node is a Vesper server's or Mosaic's (refused, plainly).

## Vesper Camera

The Launcher's Home has one switch, "Vesper Camera", and one list, "What to show": video-call programs
on the PC then see a webcam with that picture (no sound). Not in the setup.

- The service keeps the switch and the choice (`camera.json` in the state folder), and asks the
  site's server for the list with the machine's Launcher key
  (`GET /api/v1/updates/launchers/{machineId}/pictures`): the running IDN outputs of the screens, by
  the screens' names, and Transept's program and vertical version while they are sent.
- The tray app runs the program (the person's session), stops it with the switch or itself, and
  starts it again after 1, 2, 5, 10, 30, then 60 s when it ends by itself. While the camera is on, the
  tray stays at sign-in even with "Show the Launcher's icon" off.
- The site's encryption: the program receives through the PC's IDN Node (`IDN_NODE` names the one
  the Launcher hosts for the PC's link; otherwise it finds the machine's own).
- Packages, drivers and the camera's name: `docs/PACKAGING.md`, "Vesper Camera".

## Deferred (said so in Oriel where it matters)

Windows install tested on a real PC (the Launcher's installer, its self-update through the
scheduled helper task, a Windows display box with auto sign-in); `dxcompiler.dll` next to the
Windows `idn-display` (without it wgpu falls back to FXC); the full licence texts of the
non-MIT/Apache crates in the IDN programs (cargo-about); a real self-update of an installed
`vesper-launcher` `.deb` (tested with a fake dpkg and systemd); a display box joined to a real
site end to end (tested with fakes for the IDN Node and the site, and the server's join code
against the real Site Manager); a real upgrade of an installed `.deb`
(rounds 1 and 2 test the update and rollback logic with a fake product); the tray app run on a
real desktop (round 2 builds it and screenshots its page, not its tray icon).

## Owner questions answered (recommendations)

1. **Signing keys:** Ed25519 / minisign format; owner generates and holds the private key
   offline; public key compiled in and installed with the installer.
2. **Where updates come from:** the site's Vesper server, fed by an admin uploading signed
   packages in Oriel. LAN-only.
3. **New crate/binary:** yes, `vesper-launcher` (service + local API), plus a Tauri tray UI in
   `apps/launcher-tray` (round 2); servers use Vesper Site Manager ▸ Devices instead.
4. **Per-machine credentials (round 2):** IDN's per-program audience (`app:vesper-launcher`)
   plus a binding of key ID → machine ID at the site's server, made by the existing pairing
   (code or approval). Not an IDN enrollment of the Launcher: that would put a second IDN
   identity on every Vesper box and the whole IDN library into the Launcher, and IDN has no
   way to bind a key to its holder anyway.
5. **The wizard in the Launcher's own page** (not a separate UI in the tray): one UI, the
   same in the tray window and in a browser on the machine; the tray stays a thin shell.
