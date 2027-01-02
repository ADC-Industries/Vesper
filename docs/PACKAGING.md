# Packaging

How to build Vesper's packages, what each one installs, and how to test the Windows builds.
Everything is built on Linux (Ubuntu LTS, amd64); the Windows packages are cross-built.

| Package | Built by | Output (in `packaging/out/`) |
|---|---|---|
| Vesper server, Launcher (with its tray), Linux | `packaging/linux/build-deb.sh` | `vesper_<version>-2_amd64.deb`, `vesper-launcher_<version>-2_amd64.deb` |
| Vesper server, Windows | `packaging/windows/build-server.sh` | `vesper-server-<version>-setup.exe` |
| Vesper Launcher (with its tray), Windows | `packaging/windows/build-launcher.sh` | `vesper-launcher-<version>-setup.exe` |
| Vesper Oriel, Linux | `packaging/oriel/build.sh linux` | `Vesper Oriel_<version>_amd64.deb`, `Vesper Oriel_<version>_amd64.AppImage` |
| Vesper Oriel, Windows | `packaging/oriel/build.sh windows` | `Vesper Oriel_<version>_x64-setup.exe` |
| Vesper Site Manager, Linux | `packaging/site-manager/build.sh linux` | `Vesper Site Manager_<version>_amd64.deb`, `Vesper Site Manager_<version>_amd64.AppImage` |
| Vesper Site Manager, Windows | `packaging/site-manager/build.sh windows` | `Vesper Site Manager_<version>_x64-setup.exe` |
| Vesper Transept, Linux | `packaging/transept/build.sh linux` | `Vesper Transept_<version>_amd64.deb`, `Vesper Transept_<version>_amd64.AppImage` |
| Vesper Transept, Windows | `packaging/transept/build.sh windows` | `Vesper Transept_<version>_x64-setup.exe` |
| Vesper Cantor, Linux | `packaging/cantor/build.sh linux` | `Vesper Cantor_<version>_amd64.deb`, `Vesper Cantor_<version>_amd64.AppImage` |
| Vesper Cantor, Windows | `packaging/cantor/build.sh windows` | `Vesper Cantor_<version>_x64-setup.exe` |

**No IDN Node package** (0.2.0 and later; owner, 2026-11-28): the server hosts the machine's IDN
Node itself (`docs/MOSAIC-DISPLAY-PLAN.md` §6a), so no installer or package of
Vesper's installs an IDN Node. The `vesper-idn-node` package and the Launcher's bundled
`idn-node\` folder of earlier releases are retired: nothing updates, offers or drives them any
more (no display box was ever set up with them, so there is no migration), and old
`vesper-idn-node` packages in a site's update channel are listed as "IDN Node (retired)".

**No IDN components either** (IDN v0.4.40-Beta75). Since 0.4 IDN ships no installers, packages or
UI of its own: a release's assets are components for the installers of the applications that
carry IDN (`idn-{linux,windows}-x64-VER-TAG.zip`, laid out as IDN's `docs/LINUX-COMPONENTS.md`
and `docs/WINDOWS-COMPONENTS.md` say). Vesper ships none of them: the server and Vesper Mosaic
compile in the Node (`idn_node::host`) and the server the Site Manager
(`idn-site-manager`), captions, OMT and FFmpeg's adapter, so only a few of IDN's helper programs
run beside them (below).
What the zips would add isn't used: `idn-session` (a desktop session's helper: its services,
notices and remote support's screen), the Node's service programs (`idn-aoip`,
`idn-display`, …; they run only when a machine's settings turn them on), the Virtual Audio and
Display drivers, the plug-ins, and `idn-release` (a build machine's tool for signing releases the
Site Manager delivers; Vesper delivers its own). Nothing new in `Depends:`: the zip's `idn-node`
needs `libodbc2` for its SQL module, but Vesper builds the Node without IDN's `odbc` feature on
Linux (Windows' `odbc32.dll` is part of the system). The exceptions are a few of IDN's helper
programs, built or fetched by Vesper's own scripts ([IDN's helper programs](#idns-helper-programs-idn-codec-ffmpeg-ffprobe)):
`idn-codec`, FFmpeg's `ffmpeg` and `ffprobe`, and rclone with the server, and `idn-display` with
the Launcher ([Vesper Camera](#vesper-camera)). The helpers IDN starts by name (the
desk's plugin host) are no programs of their own: `vesper` carries them
([IDN's helpers in vesper](#idns-helpers-in-vesper-itself)). A Node hosted by Vesper is carried by it
(`host::Config::product`: `vesper`, `vesper-mosaic-display`, with the program's version and the
automation key's public half): the Site Manager shows the carrier, and a release it offers is
refused (logged; Vesper's own updater installs updates). Nothing registers a carrier with
`idn-node update carrier`: that is for a separately installed Node.

`packaging/out/` and `packaging/downloads/` are gitignored: never commit packages or downloads.
The scripts honour `CARGO_TARGET_DIR`. They are heavy builds; on a machine shared with other
builds, run one at a time. The ones that build the server first run
`scripts/fetch-propresenter-proto.sh`: the ProPresenter 7 schemas the importer is built from are
not in the repository; the script downloads them at a pinned commit, checks every file's SHA-256,
and puts them in `target/propresenter-proto/` (or `$PROPRESENTER_PROTO_DIR`), downloading nothing
when they are already there (`crates/pro-import/PROTO.md`).

The scripts that build a web frontend (Oriel's, Vesper Site Manager's, the Launcher's window)
install the npm dependencies once at the repository's root (`npm ci`: npm workspaces, one
`package-lock.json` for every app in `apps/` and the shared packages in `packages/`) when the root
`node_modules/` isn't there yet.

## Vesper server for Linux (`.deb`)

```sh
sudo apt install build-essential pkg-config clang cmake dpkg-dev libasound2-dev \
  libavcodec-dev libavformat-dev libavutil-dev libswscale-dev libswresample-dev \
  libvulkan-dev glslc
packaging/linux/build-deb.sh            # the schemas, cargo build --release, npm run build, then the .debs
packaging/linux/build-deb.sh --no-build # package what is already built
packaging/linux/smoke-test.sh           # install them in throwaway containers (podman) and run them
```

The package is built for the Ubuntu release it is built on: its library dependencies come from
that machine (`dpkg-shlibdeps`), FFmpeg's sonames above all (`libavcodec62` = FFmpeg 8 on Ubuntu
26.04). Build it on each Ubuntu LTS you support. Ubuntu 24.04's FFmpeg 6 is older than the
server's FFmpeg bindings support, so 24.04 isn't one of them.

What it installs:

| Path | What |
|---|---|
| `/usr/bin/vesper` | the server |
| `/usr/lib/vesper/rclone` | rclone v1.76.1, unchanged, for cloud backup ([below](#cloud-backup-rclone)); the service finds it by `IDN_RCLONE`; licence in `/usr/share/doc/vesper/RCLONE-NOTICE.txt` |
| `/usr/lib/vesper/idn/bin/` | IDN's programs folder ([below](#idns-helper-programs-idn-codec-ffmpeg-ffprobe)): `idn-codec` (built from the pinned IDN release), FFmpeg's `ffmpeg` and `ffprobe` (unchanged) |
| `/usr/lib/vesper/idn/lib/` | their FFmpeg: BtbN's LGPL-only shared FFmpeg 8.1, unchanged, under its sonames (only IDN's helpers use it; the server uses Ubuntu's); `FFMPEG-NOTICE.txt` and `FFMPEG-LICENSE.txt` in `/usr/share/doc/vesper/` |
| `/usr/share/vesper/ui/` | Oriel's web build, served to browsers at `http://<box>:5555/` |
| `/usr/share/vesper/scripture/` | the bundled Bible translations (`*.vbible`, [below](#bible-translations)); sources in `/usr/share/doc/vesper/SCRIPTURE-SOURCES.txt` |
| `/usr/lib/systemd/system/vesper.service` | the service (below), enabled and started on install |
| `/usr/lib/systemd/system/vesper-prepare-gpu.service` | the shaders for the next start ([below](#the-first-start-vesper-prepare-gpu)); only the package's postinst starts it |
| `/usr/lib/sysusers.d/vesper.conf` | the `vesper` system user, in the `render`, `video` and `audio` groups |
| `/etc/default/vesper` | extra options (`VESPER_ARGS`, `RUST_LOG`); a conffile, kept on upgrades |
| `/var/lib/vesper/` | the data folder (libraries, media, settings), the `vesper` user's home |
| `/var/cache/vesper/` | caches (Mesa's shader cache) |
| `/etc/vesper/launcher.d/vesper.json` | the server as one of the Launcher's products (a conffile) |

The server's package depends on **`vesper-launcher`** ([below](#vesper-launcher)), which the
Launcher-only machines install alone:

| Package | Path | What |
|---|---|---|
| `vesper-launcher` | `/usr/bin/vesper-launcher`, `/usr/lib/systemd/system/vesper-launcher.service` | the Launcher, enabled on install, started on every install and upgrade |
| | `/etc/vesper/launcher.json` | its configuration (itself as a product, for its self-update); a conffile; more products in `/etc/vesper/launcher.d/*.json` |
| | `/var/lib/vesper-launcher/` | its state: kept packages, its manifest, the site's Launcher key, `roles.json` |
| | `/usr/share/vesper-launcher/ui/` | the Launcher's window (`launcher.html` and its `assets/`: Oriel's web build's Launcher page), served by its local API ([below](#vesper-launcher)) |
| | `/usr/bin/vesper-launcher-tray`, `/usr/share/applications/vesper-launcher-tray.desktop` | the tray icon and window (desktops), from the menu |
| | `/etc/xdg/autostart/vesper-launcher-tray.desktop` | the tray at every log-in in a desktop session (`--autostart`: the icon only; a conffile) |

**One package for the Launcher and its tray** (after 0.2.0; owner, 2026-11-29): `vesper-launcher`
carries the tray, as the Windows installer does. Its `Depends` are the Launcher's own libraries;
the tray's GUI libraries (WebKitGTK 4.1, GTK, `libayatana-appindicator3-1`: what `dpkg-shlibdeps`
finds for the tray beyond the Launcher's, one run over both binaries so a library both use gets
the higher minimum version) are **`Recommends`**. A desktop installed with `apt install` gets
them; a headless server or display box installed with `apt install --no-install-recommends` gets
no desktop stack, and the tray simply isn't started there (XDG autostart runs only in a desktop
session; nothing in the Launcher's service or the package's maintainer scripts runs the tray).
The Launcher's own updates install its package with `--no-install-recommends` (apt would
otherwise install a `Recommends` that is new in an upgrade): a desktop keeps the libraries its
tray package brought (recommended, so `apt autoremove` keeps them), a headless machine doesn't
get them. **Upgrading from 0.2.0's `vesper-launcher-tray` package:** `vesper-launcher` has
`Replaces: vesper-launcher-tray` and `Provides: vesper-launcher-tray` and ships every file that
package had (its doc folder too), so dpkg takes the files over and removes the old package
itself ("disappeared"); no `Breaks`, which apt could only satisfy by removing the package, and
the Launcher's apt never removes one (`--no-remove`, below). On a minimized Ubuntu (dpkg's
`path-exclude` of `/usr/share/doc`) the tray's doc files can't be taken over, so the old package
stays listed as installed, holding only those left-out files (harmless; `apt remove
vesper-launcher-tray` drops it and nothing else). An unedited autostart entry becomes
the new one; an edited one is kept (`confold`). `packaging/linux/smoke-test.sh` tests both
upgrades (a desktop with the tray's package, a headless machine without it) the way the
Launcher's self-update runs apt.

**Dependencies.** `Depends` is what the binary links, found by `dpkg-shlibdeps` (`ldd` mapped to
packages, with minimum versions): FFmpeg's runtime libraries (`libavcodec`, `libavformat`,
`libavutil`, `libswscale`, `libswresample`, from Ubuntu's archive, never bundled), ALSA
(`libasound2t64`), libc and libgcc. Added by hand, because they are loaded at run time where
`ldd` can't see them: `libvulkan1` and `mesa-vulkan-drivers` (wgpu; Mesa's lavapipe is the
software fallback on a box without a GPU; since GPU captions the binary also links
`libvulkan.so.1` itself, for whisper's Vulkan backend, so `dpkg-shlibdeps` finds `libvulkan1` too), `mesa-va-drivers` (VA-API decode on AMD),
`avahi-daemon` (the box's `<host>.local` name; the server announces `_vesper._tcp` over mDNS
itself), `fonts-dejavu-core` (slide text needs at least one system font), and `systemd` /
`init-system-helpers` for the maintainer scripts. `Recommends`: `intel-media-va-driver` (VA-API
on Intel) and `fonts-liberation`. `Suggests`: `libreoffice-impress` (slide pictures for PowerPoint
imports, see below).

**The service** (`vesper.service`) is for network-only boxes: no display attached, every screen
out over IDN Open Protocol (compatible with NDI®). It runs
`vesper --data /var/lib/vesper --ui-dir /usr/share/vesper/ui $VESPER_ARGS` as `vesper`, restarts
after a crash, and stops cleanly on SIGTERM. Logs: `journalctl -u vesper`. The pairing
code isn't in it: see it in Vesper Site Manager, or with `vesper-launcher site create` on the server.

**Its programs** (`docs/PROGRAMS-PLAN.md`): the `vesper` the unit starts runs the server's programs
(`vesper --role node`, `--role desk`, `--role display`, `--role switcher`, `--role control`), starts one
that crashed again within a second, and does nothing else. Each line of the log begins with its program's name (`[control] …`). At a stop
only that first process gets SIGTERM (`KillMode=mixed`) and it stops the others in order, at most
15 s each for the switcher, the desk and the display (their recordings are finished), 20 s for
control and 8 s for the node, within `TimeoutStopSec=80`. `OOMPolicy=continue`: one program
ended by the kernel for memory doesn't take the service down. Their private sockets are in
`/run/vesper` (`RuntimeDirectory=`, mode 0700). `vesper --one-process …` runs it all in one process,
for a debugger. On Windows the scheduled task starts that first `vesper.exe`; its programs are in a
job object, so they end with it however it ends.

**Hardening**: a read-only system (`ProtectSystem=strict`; only `/var/lib/vesper`,
`/var/cache/vesper`, `/run/vesper`, `/run/idn-node` and a private `/tmp` are writable), no home folders, one
capability (`CAP_NET_BIND_SERVICE`, for the hosted IDN Node's PTP ports 319/320), no new
privileges, kernel tunables/modules/logs/clock protected, `DevicePolicy=closed` with only the GPU
(`char-drm`), the sound cards (`char-alsa`) and the HDMI-CEC adapters (`char-cec`) allowed, address families limited to IP, netlink
and Unix sockets. Left off on purpose: `MemoryDenyWriteExecute` (the GPU drivers' shader
compilers generate code), `PrivateDevices` (it hides `/dev/dri` and `/dev/snd`),
`RestrictRealtime` (audio threads) and any network restriction (it is a network server: API on
5555/tcp, the site on 5959 and 29202, mDNS on 5353/udp, IDN's own ports). The site's discovery
server is always on IDN's standard port 5959/tcp (nothing in Vesper moves it: no option, setting
or environment variable), so firewalls open that one port; machines join a site by its server's
host alone. 0.2.0's `--site-discovery-port` is still accepted in `VESPER_ARGS`, so an upgraded
server starts, but it is ignored with a warning in the log: remove it. A site that had been moved
off 5959 with it is on 5959 after the upgrade, and the machines that joined it at the old port join
it again by its host alone.

**Vesper Cantor's in-ear phones** (while Cantor is on): the musicians' phones reach the server
on 29215/tcp (HTTPS, the phones' port: the desk's in-ear side for an `iem:<mix>` token alone,
IDN's desk network port; its certificate the site's) and take the audio on 29224/udp (IDN's
in-ear flow, unicast; another free port when taken, which the desk names to the phone) and on
the multicast group's 29253/udp. Their talkback goes through IDN Voice (the Site Manager's port
+ 1, 29203/tcp). A firewall that limits ports opens 29215/tcp and 29224/udp to the stage's
Wi-Fi; nothing needs forwarding. On Windows the installer's "Vesper Server" rule (the program)
already covers them.

**Remote access** (machines and apps off site; protocol README, "Remote access"): only two ports
need to reach the site's server from outside, UDP 29206 (the site's one door: the machines' link,
IDN Voice and site media; forwarded on the router, asked of it, or hole punched) and the link's
HTTP port 8080/tcp (the WebSocket link, normally behind a TLS proxy or the Cloudflare tunnel,
which needs no port open at all). The settings are the site's Site Manager's (Vesper Site Manager ▸
Remote access); nothing else of IDN's needs forwarding.

**The machine's IDN Node** runs in the server's node program (`docs/MOSAIC-DISPLAY-PLAN.md` §6a): no separate
IDN Node program is installed for it. Its state is in `/var/lib/vesper/idn-node` and it listens at
the machine's endpoint `/run/idn-node/node.sock`. That folder is the machine's, shared with a
separately installed Node, so no unit declares it as its `RuntimeDirectory=` (systemd would re-own
it and the socket in it to the unit's user at every start): each package that hosts the Node ships
a tmpfiles.d line, `d /run/idn-node 0770 root idn -` (made at boot, in postinst and again before
the service starts), and the units only add it to `ReadWritePaths=`; `vesper` is in group `idn` (`vesper.sysusers` creates the group when missing), so
IDN programs of that group on the machine use it. One Node per machine: when an IDN Node already
runs (one installed by hand, or an earlier Launcher's), the server is its client and leaves it
running (`After=idn-node.service`). `VESPER_ARGS="--idn-node client-only"` never hosts it (for a
machine whose admin keeps a separately installed Node). While a machine that
is to have a Node has none running, Transept's switcher and Cantor's desk take no receiver on the
network (nothing goes out unencrypted because a Node was late); `IDN_NODE=off` in
`/etc/default/vesper` says that the machine works without one. Screens ▸ Channels (when there is a problem) and `GET /api/v1/site`
(`idnNode`) show which it is.

**Upgrades and removal.** An upgrade restarts the service and keeps `/etc/default/vesper`, and an
admin's `systemctl disable vesper` stays in force. `apt remove` stops it; installing again
afterwards starts whichever unit was enabled (a display box keeps `vesper-display`). `apt purge` deletes the
cache but **keeps `/var/lib/vesper` and the `vesper` user**: that folder holds the church's
libraries and media, so it is deleted by hand once it is backed up.

**Display boxes** (screens on attached monitors or projectors, HDMI / DisplayPort) run
`vesper-display.service` instead of `vesper.service`: the same server, user, hardening and
`/etc/default/vesper`, ordered after the boot splash (`plymouth-quit-wait.service`) and in
conflict with `vesper.service`. The server drives the displays itself with kernel mode setting
(no desktop, compositor or auto-login user: see `docs/DISPLAY-OUTPUTS-PLAN.md`), so nothing else
is installed. The package ships the unit but doesn't enable it:

```sh
sudo systemctl disable --now vesper && sudo systemctl enable --now vesper-display
```

The box must not run a desktop session on the same graphics card (the server has to be the
card's DRM master); a display output says so when it can't drive its display. Upgrades restart
whichever of the two units is enabled. On a box with displays that should stay off, add
`--no-displays` to `VESPER_ARGS`. The server creates `portable/` in an empty data folder itself
(the installers still create it).

**Smoke test** (`packaging/linux/smoke-test.sh`, podman, never the host): in a clean container of
the build machine's Ubuntu release, `apt` installs the `.deb` with its dependencies, `vesper
--help` runs, the user, groups and data folder exist, `systemd-analyze verify` accepts the unit,
and nothing in `ldd` is missing, and nothing of the retired IDN Node package is installed. Then
a container boots systemd (the
Launcher configured with GitHub checks off, so it makes no network calls of its own): the
service starts by itself (Mesa's software renderer, no GPU there), serves the UI and `GET
/api/v1/server` on 5555 and hosts the machine's IDN Node (`idnNode.mode` hosted, its socket in
`/run/idn-node`), the Launcher installs signed packages from its local API and has no IDN Node
product, and `apt purge` keeps `/var/lib/vesper`.

### The first start: `vesper prepare-gpu`

A graphics driver compiles a program's shaders the first time it meets them and keeps them in a
cache on disk. With that cache empty (a new install, an update with other shaders, a new driver)
Vesper Transept's engine was ready 5.3 s after the start instead of 0.5 s, and its program took
1.5 GB of memory for a moment instead of 0.2 GB (a Radeon 680M, 2027-01-01, medians of 5 starts).
The rest doesn't wait for it: the server answered and the first picture was there after 0.4 s
either way.

So the package has them compiled before the new server starts: `vesper prepare-gpu` makes every
pipeline of the renderer (`render::prepare_gpu`), of the windows on monitors and of Transept's
engine (`idn_switcher::prepare_gpu_on`) on the device the server would use, says in one line what
came of it, and ends; the memory goes with it. After it the engine was ready 0.3 s after the
start. It took 9 s and 1.4 GB there, more than that start: it also makes what Transept needs only
later. With nothing new to compile it takes 0.2 s.

The package's postinst starts it as `vesper-prepare-gpu.service` on every install and
upgrade, before it starts or restarts the server: on an upgrade the old server runs on meanwhile,
so the installation takes those seconds longer and the server is away no longer. (Short of
memory, the kernel ends the preparing first, never the old server for it.) The unit has the
server's user, groups, `HOME`, `XDG_CACHE_HOME` and `VESPER_ARGS`, or the server wouldn't find
the cache: change them in both. It ends after 60 s at the latest, and nothing it does fails the
installation (no GPU: nothing to prepare). `journalctl -u vesper-prepare-gpu` has its line.

**A graphics driver updated later** empties the cache in effect, and nothing prepares it again: the
next start of Transept compiles once more, as above, and the screens, the sound and the apps don't
wait for it. Compiling at the driver's update instead (a dpkg trigger, a timer) would take that
memory and processor time at a moment nobody chose, perhaps during a service (Ubuntu updates
drivers by itself), beside a server that goes on with the old driver. Who wants it ready before the
restart runs `sudo systemctl start vesper-prepare-gpu`.

## Turning services off: `vesper services`

One package has everything; what a server isn't meant for can be turned off, in Vesper Site
Manager, in the Launcher, or on the machine:

```sh
vesper services                          # what it does, how each is, who uses it
vesper services disable cantor           # refused while in use, saying by whom
vesper services disable cantor --force   # all the same: a recording is finished and saved first
vesper services enable cantor
vesper services restart screens
vesper services --json                   # for scripts
```

The names are `screens`, `cantor`, `transept`, `codex` and `core` (which can only be restarted).
The command asks the server that runs, at `127.0.0.1:5555` (another port:
`--server 127.0.0.1:6000`), and starts nothing; it exits with 1 when the server isn't running or
refuses. It works from the server machine itself, not with `--no-trust-localhost`. On Windows it is
`vesper.exe services`, from the server's folder. In a container:

```sh
podman exec <container> vesper services disable screens
```

The choice is kept in the data folder (`machine/services.json`, `machine/cantor.json`,
`machine/transept.json`), so it lives through restarts, updates and a new container on the same data.

## Cloud backup: rclone

Cloud backup (Vesper Site Manager ▸ Cloud backup) is IDN's: the Site Manager and each machine's Node
copy with **rclone v1.76.1**, and IDN runs only that exact file (it checks its SHA-256 against
the pins in `idn_cloud::PINNED`). The server packages ship it unchanged:

- `packaging/fetch-rclone.sh linux-amd64|windows-amd64` downloads the release zip from
  `downloads.rclone.org`, checks it against rclone's `SHA256SUMS`, unpacks the program, checks it
  against IDN's pin (Linux `61cf690c…2192`, Windows `a85e45ea…80c7`) and puts it in
  `packaging/downloads/rclone-<platform>/` (ignored by git; never commit it). Any mismatch
  stops the build. `build-deb.sh` and `windows/build-server.sh` call it every time; a file already there that
  matches the pin is used as it is (no download). Other platforms (arm64) have no pin here and
  aren't packaged.
- **Where:** IDN looks at `IDN_RCLONE`, else beside the program (`rclone`/`rclone.exe` in the
  programs folder). Windows: `rclone.exe` beside `vesper.exe`. Linux: `/usr/lib/vesper/rclone`
  (not `/usr/bin`, where Ubuntu's own `rclone` package would clash), named by
  `Environment=IDN_RCLONE=/usr/lib/vesper/rclone` in `vesper.service` and
  `vesper-display.service`; running `vesper` by hand, set it yourself.
- **Licence:** MIT, `packaging/RCLONE-NOTICE.txt` (installed as
  `/usr/share/doc/vesper/RCLONE-NOTICE.txt`, `licenses\RCLONE-NOTICE.txt` and in
  `LICENSES.txt`), named in `COPYRIGHT`.
- **A folder remote on Linux:** the service runs with `ProtectSystem=strict`, so a folder outside
  `/var/lib/vesper` (a NAS mount) is read-only to it. Allow it with a drop-in
  (`systemctl edit vesper`: `[Service]` `ReadWritePaths=/mnt/backup`).
- **Tests:** the server's cloud backup tests that copy (`site::cloud_backup`, ignored) need it:
  `IDN_RCLONE=<path to rclone v1.76.1> cargo nextest run -p vesper-server --test server
  --run-ignored all site::cloud_backup`.
- **Alerts and "Test my backup"** use the same rclone: a copy that fails or hasn't finished for
  the days set (default 2) shows in red / amber on Vesper Site Manager ▸ Cloud backup and as a dot on its tab;
  "Test my backup" reads every copy back from the remote without restoring it, every byte at the
  speed cap, so on a large library it takes as long as a download (some storage providers charge
  for what is read back). Its report lists files missing, different or unreadable.
- The Launcher's and Mosaic's packages don't carry it: a PC's or display box's Node
  usually holds nothing to copy, and one that does says "backup program not installed".

## IDN's helper programs: idn-codec, ffmpeg, ffprobe

Some of IDN's parts in the server run one of IDN's own programs instead of running in its
process (IDN's `docs/HOSTING.md`, "IDN's programs beside yours"), and IDN looks for them **only in
its programs folder**, never on the `PATH`:

| Program | Run by | Without it |
|---|---|---|
| `idn-codec` | IDN Voice (a channel as a source: the phones' talkback into the desk; its in-ear feeds), the Site Manager's site media (machines off site), and IDN's media worker: the library's details, thumbnails and preview copies, and the offline desk's MP3, Opus and FLAC exports | Voice says "needs idn-codec on this machine" for those channels; site media doesn't run (Vesper Site Manager ▸ Remote access shows why); the media worker's jobs run in the `vesper` program instead (`vesper --idn-media-worker`, a process of its own) |
| `ffmpeg`, `ffprobe` | nothing since IDN v0.4.56-Beta91 (IDN Data's video downloads alone, which Vesper doesn't use); still in the packages | nothing |

`idn-codec` must be of the IDN release the server is built with: IDN refuses a media worker of
another version. `packaging/idn-helpers.sh` builds it from the pinned release.

**The programs folder** is set by the server before anything of IDN starts
(`vesper_idn_host::programs::init`, which calls IDN's `idn_common::paths::set_programs_dir`, and
the hosted Node gets the same folder): `--idn-programs DIR`, else `VESPER_IDN_PROGRAMS`, else
`/usr/lib/vesper/idn/bin` when the program's prefix has it (the Linux package; looked for on
Linux only, so a Windows install at a drive's top folder never looks in a `C:\lib\…` any user
can make), else the program's own folder (the Windows install folder, a development build's
`target/<profile>/`).
The log says the folder and each helper missing at start, and the IDN doctor (Oriel ▸ Help ▸
Diagnostics, `GET /api/v1/diagnostics/idn`) has a group "Helper programs": one check per helper
(`idn-codec`, rclone), a warning naming what stops working when one is missing.

**FFmpeg for the helpers: bundled, on Linux too** (owner, 2026-12-15). An exception to Vesper's
rule that Linux uses the system FFmpeg, for IDN's helpers alone: the server keeps Ubuntu's
FFmpeg. They carry **BtbN's LGPL-only shared FFmpeg 8.1** (the same month-end autobuild as the
Windows server's, and the family IDN's own components carry):

- `packaging/linux/fetch-ffmpeg.sh` downloads `linux64-lgpl-shared-8.1`, pinned by URL and
  SHA-256, into `packaging/downloads/ffmpeg-linux64/` (ignored by git; never commit it), and
  refuses a build configured with `--enable-gpl`. Windows: `packaging/windows/fetch-ffmpeg.sh`
  (the server's FFmpeg, already shipped). Move both pins together.
- `packaging/idn-helpers.sh linux-x64|windows-x64` builds `idn-codec` from the **pinned IDN
  release** (the checkout cargo made for Vesper's `Cargo.lock`, found with `cargo metadata`; IDN's
  own `Cargo.lock`; IDN's documented command, `-p idn-ffmpeg --features gpu,sound`, the
  package's one program) against that FFmpeg (`FFMPEG_DIR`), in its own target folder
  `$CARGO_TARGET_DIR/idn-helpers-build` (another lock and another FFmpeg than the workspace's:
  nothing of the server is rebuilt), and stages it with FFmpeg's own `ffmpeg` and `ffprobe`
  (never built here: unchanged from the same build) in `$CARGO_TARGET_DIR/idn-helpers/<platform>/`.
  On Linux `idn-codec` gets the run path `$ORIGIN/../lib` (IDN's layout: `bin/` and `lib/` side by
  side, `docs/LINUX-COMPONENTS.md`; BtbN's `ffmpeg` and `ffprobe` have it already), and the script
  checks that every program finds all its libraries and takes FFmpeg only from `lib/`.
  `build-deb.sh` and `windows/build-server.sh` run it (`--no-build` with theirs).
- Why not IDN's release zip: it carries the same programs, but 212 MB of other IDN programs
  with them, and no FFmpeg headers to build against; building `idn-codec` from the tag Vesper
  pins, against exactly the FFmpeg it ships with, keeps it in step with the IDN compiled into
  the server.

**Where:** Linux: `/usr/lib/vesper/idn/bin/{idn-codec,ffmpeg,ffprobe}` and FFmpeg's seven
libraries in `/usr/lib/vesper/idn/lib/` (`libavcodec.so.62`, `libavdevice.so.62`,
`libavfilter.so.11`, `libavformat.so.62`, `libavutil.so.60`, `libswresample.so.6`,
`libswscale.so.9`). Their `Depends` are what `dpkg-shlibdeps` finds beyond those (it maps the
FFmpeg sonames to Ubuntu's packages, so those names are left out). Windows: `idn-codec.exe`,
`ffmpeg.exe` and `ffprobe.exe` beside `vesper.exe`: the install folder is IDN's programs
folder there, and they use the FFmpeg DLLs already beside it (nothing twice).

**Sizes** (uncompressed, Linux): `idn-codec` 28 MB (stripped), `ffmpeg` 0.5 MB, `ffprobe`
0.2 MB, FFmpeg's libraries 178 MB: 198 MB more installed, about 65 MB more in the xz-compressed
`.deb`. On Windows the three programs only (the DLLs were there already).

**Licences:** `idn-codec` is IDN's (MIT OR Apache-2.0, like the IDN compiled into the server);
FFmpeg LGPL (this build LGPL-3.0), unmodified, linked dynamically and replaceable:
`packaging/linux/FFMPEG-NOTICE.txt` (which build, its source, the offer to provide it) and
BtbN's `LICENSE.txt` as `/usr/share/doc/vesper/FFMPEG-NOTICE.txt` and `FFMPEG-LICENSE.txt`;
on Windows `licenses\FFMPEG-NOTICE.txt` (now naming the helpers) and `FFMPEG-LICENSE.txt`.

**Tests:** `vesper-idn-host`'s unit tests (`programs::`: the folder's rule, which helpers are
found where), the doctor's (`idn_doctor::tests`), and `site::remote_access::site_media_*` in the
server's tests: without `idn-codec` site media says so; with the helpers built
(`packaging/idn-helpers.sh linux-x64`, or `VESPER_IDN_PROGRAMS` naming their folder) its gateway
runs (skipped, saying so, when they aren't built; needs nextest's process per test).
`packaging/linux/smoke-test.sh` checks the installed helpers and their libraries.

**Not carried yet:** IDN's `idn` program (the offline desk on a machine: next release). The
offline desk's plugin host is `vesper` already, like the live desk's.

## IDN's helpers in vesper itself

Since IDN v0.4.37-Beta72 a host program can carry IDN's helpers in its own executable (IDN's
`docs/HOSTING.md` §6, "Helpers in your own executable"): every helper `NAME` IDN starts is then
the host program again, `vesper --idn-helper NAME ARGS…`, always in a process of its own. The
server does this first thing in `main` (`vesper_idn_host::helpers::run_if_asked`, right after the
captions worker), so a helper's process sets up nothing of the server (no log, no settings, no
GPU), and every helper it starts in turn is `vesper` too.

| Helper | Started by | In |
|---|---|---|
| `idn-plugin-host` | Vesper Cantor's desk (its CLAP/VST3 plugins: a crashing plugin takes only that process down; the desk plays that sound dry and starts it again) | `vesper` (`vesper-idn-host`'s feature `plugin-host`) |

Nothing else is carried: Vesper Mosaic and the Launcher start no helper, and the Nodes
Vesper hosts run no IDN module and are no machine service, so IDN's `idn`, `idn-node`,
`idn-session`, `idn-switcher`, `idn-display` and `idn-aoip` are never started (`vesper
--idn-helper` with one of those names, or any other, says so and exits 2). `idn-codec` stays a
program of its own in IDN's programs folder ([above](#idns-helper-programs-idn-codec-ffmpeg-ffprobe)).
The packages no longer install `idn-plugin-host`: dpkg removes `/usr/bin/idn-plugin-host` on the
upgrade, and the Windows installer moves an earlier `idn-plugin-host.exe` aside with the old
`vesper.exe` and deletes it with the previous version's files. Tests: the server's
`idn_helpers::` (a name not carried, the plugin host starting as `vesper`), and
`packaging/linux/smoke-test.sh`.

## Bible translations

The server ships public-domain Bible translations so the Bible page works offline on every box.
`scripts/fetch-scripture.sh` downloads them, each text **pinned by URL and SHA-256** (the text's, not its zip's), into
`target/scripture-download/` and converts them (`vesper-scripture-convert`, in
`crates/vesper-scripture`) into Vesper's translation format in `$CARGO_TARGET_DIR/scripture/`
(default `target/scripture/`), with `SOURCES.txt` recording each source and licence. Neither
folder is committed. Both package scripts run it when they build (or take
`VESPER_SCRIPTURE_DIR`), and stop when one is missing (`SCRIPTURE_ALLOW_MISSING=1` goes on
without it, with at least one).

| ID | Translation | Source | Licence |
|---|---|---|---|
| KJV | King James Version | ebible.org `eng-kjv_vpl.zip` | public domain (in the UK, Crown patent) |
| ASV | American Standard Version (1901) | ebible.org `eng-asv_vpl.zip` | public domain |
| WEB | World English Bible | ebible.org `eng-web_vpl.zip` | public domain |
| BSB | Berean Standard Bible | bereanbible.com `bsb.txt` | public domain (dedicated, 2023) |

Only the 66 books of the Protestant canon are kept; supplied-word brackets and paragraph marks
are removed. A source that can't be reached, or whose file no longer matches its pin (ebible.org
refreshes its files now and then), is skipped with a warning and the others still ship: check
the new file and move its pin in the script. None of the four needs an attribution line; the
format carries one for translations that do (it is put on the last generated slide).

Where the server finds them: `--scripture-dir <dir>`, by default the `scripture` folder next to
the UI folder (`/usr/share/vesper/scripture`, `<install>\scripture` on Windows), else
`target/scripture` in a source checkout; plus the data folder's `scripture/` for a church's own
files (an ID there replaces a bundled one).

### Online Bibles: the YouVersion app key

Online Bibles come from YouVersion Platform with **one Vesper project app key**, compiled into
release builds of the server. The repository is public: the key is **never committed**. It lives
only on the build machine, in a private file, `~/.config/vesper-release/youversion.key` (one
line, the key; another path with `VESPER_YOUVERSION_KEY_FILE`). `packaging/youversion-key.sh`,
sourced by `packaging/linux/build-deb.sh` and `packaging/windows/build-server.sh` (so also by
`scripts/release.sh server`) right before the server's `cargo build`, exports it as
`VESPER_YOUVERSION_KEY`, which the `vesper` binary reads with `option_env!` at compile time
(cargo rebuilds the binary when it changes). Nothing prints the key; the build logs
`YouVersion key: built in`, or, without the file, `no YouVersion key: online Bibles not built
in` and goes on: such a server shows YouVersion as "not configured in this build" in Settings ▸
Bible until a church saves its own key there (stored on that box in
`<data>/machine/scripture.json`, owner-only, never sent back to clients). A running server logs
`YouVersion: the built-in app key` at start when its build has one. Development builds and
tests never have a key (tests use a fake YouVersion on loopback).

Keep the file private (`chmod 600`). Builds through a compile cache (`RUSTC_WRAPPER=sccache`)
should be checked with that start-up line: a cache that doesn't key on the variable could reuse
a binary built without it.

## Live captions: speech models

Live captions (`docs/CAPTIONS-PLAN.md`) run whisper.cpp in a worker process that is the server's
own binary (`vesper --idn-captions-worker`), **compiled in** (IDN's `idn-captions`, built from
source by `whisper-rs-sys` with CMake: no DLL). **GPU captions** (whisper on the GPU through
Vulkan, IDN's `gpu` feature):
- **Linux:** always built in (used only when Settings ▸ Captions ▸ Processor is GPU; the CPU is
  the default). Building needs `libvulkan-dev` and `glslc` (ggml compiles its Vulkan
  shaders at build time, into the binary); running needs only the Vulkan loader (`libvulkan1`) and
  a Vulkan driver (`mesa-vulkan-drivers` for AMD and Intel, NVIDIA's own driver), which the
  package already depends on for rendering. No new package dependency. A box without a Vulkan
  GPU runs whisper on the CPU (the device IDN's worker chooses is shown in Settings ▸ Captions).
- **Windows:** not built yet: the cross build would need the Vulkan SDK's headers and loader
  import library for MinGW and `glslc` on the build machine (feature `gpu-captions` of
  `vesper-server`); the Windows server runs whisper on the CPU, and Settings ▸ Captions says so
  when GPU is chosen. The speech **models are not packaged**: they are 75 MB
(`tiny.en`) to 1.6 GB (`large-v3-turbo`) and the right one depends on the box. The server fetches
the one it needs the first time captions start, from whisper.cpp's own files on Hugging Face at a
pinned commit, checked against its pinned size and SHA-256, into the data folder's
`cache/whisper/` (`/var/lib/vesper/cache/whisper/`, `%ProgramData%\Vesper\cache\whisper\`); the
cache is left out of backups. A box without internet takes the file (`ggml-<model>.bin`) copied
into that folder by hand; it is checked against the same pin before use.

## Machine translation: translation models

Machine translation of second-language slides (`docs/DUAL-LANGUAGE-PLAN.md` §5) runs OPUS-MT
models on `candle` inside the server, **compiled in** (pure Rust: no C++ build, no DLL, no new
package dependency on either platform). The **models are not packaged**: one per language pair
(300–470 MB each), fetched the first time a pair is used (or from Settings ▸ Translation) from
Helsinki-NLP's repositories on Hugging Face at a pinned commit, each file checked against its
pinned size and SHA-256, into the data folder's `cache/translate/<pair>/`
(`/var/lib/vesper/cache/translate/`, `%ProgramData%\Vesper\cache\translate\`); the cache is left
out of backups. A box without internet takes the pair's files copied into that folder by hand
together with its `ready.json` (as written by a box that downloaded it).

## PowerPoint import: slide pictures (optional LibreOffice)

PowerPoint imports (`.pptx`, and Keynote / Google Slides exported as `.pptx`; protocol README,
"PowerPoint import") bring in what Vesper can edit and draw the rest (charts, tables, SmartArt,
other shapes, lines, EMF/WMF pictures) from a **picture of the slide**. The pictures come from
**LibreOffice**, an **optional** program on the box that holds the Codex: never bundled, never a
`Depends`. Without it an import still works: those objects are approximated (a shape as a
rectangle with its text) or left out, the first slide may use the small thumbnail the file
carries, and the import report says so slide by slide.

- **Linux:** `sudo apt install libreoffice-impress` (the `.deb` lists it under `Suggests`; about
  300 MB with its dependencies). The server finds `soffice` on the `PATH`. It runs headless with
  a profile of its own in the server's temporary folder (the service's private `/tmp`), so it
  needs no home folder and doesn't touch a LibreOffice the operator has open; fonts the slides
  use should be installed on the box (`fonts-liberation`, `fonts-crosextra-carlito` for Calibri,
  `fonts-crosextra-caladea` for Cambria) or LibreOffice substitutes them.
- **Windows:** install LibreOffice (any 7.4 or later; the default install folder,
  `C:\Program Files\LibreOffice`). The server finds `program\soffice.exe` there; no PATH change.
- **Elsewhere / another copy:** `vesper --soffice <file>` or the environment variable
  `VESPER_SOFFICE`. `--no-slide-pictures` turns the pictures off.

LibreOffice 7.4 or later is needed for the picture size option (1920 px wide); one conversion
runs at a time, with a time limit (60 s plus 10 s per slide), killed when it runs over.
**Not verified on this machine** (no LibreOffice installed here): the server's tests stand a
script in for `soffice`; the owner's checklist below has a real-deck check.

## Vesper server for Windows

```sh
rustup target add x86_64-pc-windows-gnu
sudo apt install gcc-mingw-w64-x86-64 g++-mingw-w64-x86-64 clang cmake nsis
packaging/windows/build-server.sh      # fetches FFmpeg and the schemas, cross-builds, packs the installer
```

**Toolchain: `x86_64-pc-windows-gnu`** (MinGW-w64), not `-msvc` through `cargo-xwin`. The GNU
target builds with Ubuntu's own packages, needs no Microsoft SDK download (whose licence someone
would have to accept), and is the target IDN documents for its own Windows cross-builds. The C
and C++ runtimes are linked statically, so only Windows' own DLLs and FFmpeg's are needed; the
build script checks `vesper.exe`'s imports for anything else. OMT (`idn-omt`, batch 13) adds
no runtime file on either platform: its VMX codec (libvmx, MIT, vendored in the IDN release) is
C++ compiled by the `cc` crate with the same MinGW `g++` (Linux: `build-essential`) and linked
into the binary. The FFmpeg bindings are generated
by clang for the MinGW target, with clang's AMX intrinsics headers skipped (bindgen can't lay
out their tile type, and FFmpeg doesn't use it).

Live captions' whisper.cpp is built by CMake with the same MinGW compilers and linked in
statically (no libgomp: OpenMP is off; no libstdc++ or libwinpthread DLL). ggml drops
the `lib` prefix from its static libraries on every Windows build (`ggml.a`); the copy of
`whisper-rs-sys` that IDN is tested with (`[patch.crates-io]` in `Cargo.toml`) links them by that
name, so nothing has to be renamed. `whisper-rs-sys` doesn't rebuild for a changed variable, so
the script cleans a cached build that has `libggml.a` or was built with other ggml flags (a stamp
file in the target folder). `GGML_NATIVE` can't apply when
cross-compiling, so the script turns on **AVX, AVX2, FMA and F16C** (owner, 2026-11-25): live
captions need that speed, and the Windows server therefore needs a CPU with AVX2 (Intel Haswell /
AMD Excavator, 2013–2015, or later). Older CPUs can't run it.

**FFmpeg.** Windows has no system FFmpeg, so the server ships an **LGPL-only shared build** next
to `vesper.exe` (Linux keeps Ubuntu's, never bundled). `packaging/windows/fetch-ffmpeg.sh`
downloads BtbN's `win64-lgpl-shared-8.1` build, pinned by URL and SHA-256 (a month-end autobuild,
which that project keeps for about two years), into `packaging/downloads/ffmpeg-win64/`, and
refuses a build configured with `--enable-gpl`. The server links its import libraries
(`FFMPEG_DIR`) and the installer ships its DLLs (avcodec, avformat, avutil, swresample, swscale,
avdevice, avfilter). Its `ffmpeg.exe` and `ffprobe.exe` are shipped for IDN's helpers only
([IDN's helper programs](#idns-helper-programs-idn-codec-ffmpeg-ffprobe), with `idn-codec.exe`):
the server itself runs no FFmpeg tool, since IDN Beta14 media preparation probes and converts
through IDN's FFmpeg adapter on these DLLs (`docs/MEDIA-PREP-PLAN.md`; a conversion runs as a
child process of `vesper.exe` itself, `vesper media-convert`, in a lower priority class and
without a console window). On Linux
the `vesper` package no longer recommends Ubuntu's `ffmpeg` package either; nothing in the server
runs an FFmpeg tool (the `--preview` development option still opens `ffplay`). Conversions encode
H.264 on the GPU (NVENC, AMF, Quick Sync) or with OpenH264 on the CPU where the build has it.
To move the pin, see the script's header; stay on FFmpeg 8 (the major Ubuntu's build has).

Recording and streaming (`docs/RECORD-STREAM-PLAN.md`) need no new files: they encode through
the same DLLs (avcodec's NVENC, AMF and Quick Sync encoders on the GPU, OpenH264 on the CPU
where the build has it) and mux with avformat (MP4, MKV, FLV over RTMP(S), MPEG-TS over SRT).
Not yet checked on a Windows box: which of these encoders and protocols the pinned build has
(`GET /api/v1/streaming` lists the encoders the server found). On Linux they come from
Ubuntu's FFmpeg (VA-API on the church boxes), as decoding does. FFmpeg's Vulkan Video encoders
are off: `vesper` sets `IDN_VULKAN_ENCODE=off` at start (unless the environment already sets
it), because the renderer owns Vulkan in the process and a second Vulkan instance or device
made beside it can crash it (the Vulkan loader race in the `render` crate docs). VA-API, NVENC
and the CPU encoders are unaffected.

**What the installer does** (`vesper-server-<version>-setup.exe`, NSIS, needs administrator):

- installs `vesper.exe` (also IDN's helpers: [IDN's helpers in vesper](#idns-helpers-in-vesper-itself); an earlier version's `idn-plugin-host.exe` is moved aside with the old `vesper.exe` on an upgrade and deleted with it), `rclone.exe` (cloud backup, [below](#cloud-backup-rclone); moved aside and back on an upgrade too), IDN's helper programs `idn-codec.exe`, `ffmpeg.exe` and `ffprobe.exe` ([above](#idns-helper-programs-idn-codec-ffmpeg-ffprobe); moved aside and back on an upgrade too), FFmpeg's DLLs, the browser UI (`ui\`), the Bible translations
  (`scripture\`), `vesper-task.ps1` and the
  licence texts (`licenses\`: Vesper's, FFmpeg's LGPL and a notice naming the build, its source
  and the offer to provide it, rclone's MIT notice) into `C:\Program Files\Vesper`;
- creates the data folder `%ProgramData%\Vesper` (and `logs\`), readable and writable only
  by SYSTEM, Administrators and (with screens on this PC's monitors) the task's user: the
  SYSTEM task must not pick up files other users drop there, and the folder holds the site's
  and sign-ins' state (open it as an administrator to read the log);
- adds the firewall rule "Vesper Server" (inbound, the program `vesper.exe`, every profile);
- creates the local group `idn` when missing (the machine's IDN Node in the server shares its
  pipe and memory with it) and adds the person signed in at the console and the account a
  desktop task runs for; not the installer's own account (an administrator's under UAC,
  SYSTEM's when the Launcher installs silently). Membership counts from their next sign-in;
  apps of an account outside the group still work, over the network instead of memory;
- registers and starts the **scheduled task "Vesper"**: at system startup, before anyone logs
  in, as SYSTEM, no window, no time limit, normal priority. Its trigger repeats every minute
  (a no-op while the server runs), so the server is back about a minute after a crash: Task
  Scheduler's own "restart on failure" only covers a failure to launch. It runs `vesper.exe
  --data %ProgramData%\Vesper --ui-dir <install>\ui --log-file
  %ProgramData%\Vesper\logs\vesper.log --displays none` in the install folder (the previous
  run's log is kept as `vesper.log.old`). No display outputs: a SYSTEM process in session 0 has
  no desktop anyone sees (that is the next option). To keep the server stopped, disable the
  task (`vesper-task.ps1 -Stop` does, and the installer enables it again; `-Resume` enables and
  starts it by hand); ending the process isn't enough. An upgrade that fails after stopping the
  server (a file that can't be written, an account name Windows doesn't know) leaves the
  previous task as it was, enabled, so the old server still starts.

**Upgrades: stop, wait, check, log** (`packaging/windows/upgrade-steps.nsh`, shared with Vesper
Mosaic's installer). Over an installed `vesper.exe` the installer:

1. stops the server with **its own** `vesper-task.ps1` (extracted to its temporary folder, `-Stop
   -Dir <install folder>`), never the installed one: it disables and ends the task, ends every
   program run from the install folder (the `vesper.exe` that starts the server's programs first, then those and helpers such as
   Vesper Cantor's plugin host, `vesper.exe --idn-helper idn-plugin-host`, which can outlive a
   killed server) and **waits** up to 30 s for
   them to exit (`-Stop` exits 1 when one still runs; uninstalling does the same). Up to 0.5.2 the script didn't wait, and a silent NSIS `File` that can't
   overwrite a file in use skips it (its Abort/Retry/Ignore box defaults to Ignore) and carries
   on: the installer exited 0 with the old `vesper.exe`, and the Launcher found the old version
   and rolled back;
2. checks that `vesper.exe` and every DLL in the folder can be opened for writing with no
   sharing (refused while a program runs from one or holds it), up to 10 tries 1 s apart; only
   then moves them, with the icon, the task script, `ui\`, `scripture\` and `licenses\`, into
   the install folder's `previous\` (a rename on the same volume; so no old one can stay in
   place, and a later failure can put them back);
3. writes every file with its result checked (one `File` per program file, listed by
   `build-server.sh` in the stage's `program-files.nsh`).

Before step 1, while the old server still runs, the installer has the PC's graphics driver compile
the new version's shaders ([why](#the-first-start-vesper-prepare-gpu)): it writes the new
`vesper.exe` and its DLLs to the install folder's `next\`, runs `vesper.exe prepare-gpu` there as
the account the task runs as (`vesper-task.ps1 -PrepareGpu`: a task "Vesper GPU" of its own with
the same principal, removed again; at most 60 s) and deletes `next\`. One line in the install log
says how it went (`GPU: prepared in 9 s (exit 0)`); nothing there fails the installation. After a
first install (`-Install` without a task before) the same runs once the server is started.
**Not tried on Windows yet**, and one thing can only be seen there: whether the driver finds its
cache again when `vesper.exe` runs from another folder than the one it was compiled from. If not,
the first start is as slow as without it.

Any step that fails writes which file and why to the install log, shows it (a silent install:
only in the log) and aborts with exit code 2; `.onInstFailed` first puts `previous\` back (what the new version
wrote in its place is removed; a failure before the move changed nothing, so nothing is put
back), then enables and starts the previous task again. A finished installation deletes
`previous\`; so does the uninstaller. The **install log**
`%ProgramData%\Vesper\logs\install.log` gets one line per step, appended, with the time and the
installer's version (`upgrading`/`installing`, `stopped`, `removed the old …`, `files written`,
`installed`, or `FAILED: …`); it is never written through a link. When a Windows update fails
(the installer's exit code, or the health check after it) the Launcher's message ends with that
run's last lines of the log.

**"Show screens on this PC's monitors"** (the installer's Screens page, off by default; `/DESKTOP`
for a silent install; remembered for upgrades in `HKLM\Software\Vesper\Server\Desktop`): a
SYSTEM process started at boot cannot draw on anyone's desktop, so for display outputs on this
PC's own monitors the task instead runs **as one Windows account, at its logon, in its
session** (`vesper-task.ps1 -Install -Desktop [-User NAME]`), with `--displays window` and no
administrator rights, through `conhost.exe --headless` (`vesper.exe` is a console program: run
in the user's session it would otherwise get a console window, and closing that window would stop
the server; Windows 10 1809 and later). The server then runs only while that user is signed in. The account is
on the same page (`/USER=NAME` for a silent install): an upgrade shows and keeps the account
the existing task runs for (say an auto-login booth account, even when an administrator runs
the upgrade from their own account or over Remote Desktop); with the field left empty (a first
install, or an upgrade where it was cleared) it takes the user signed in at the console
(`-ConsoleUser`). An account name Windows doesn't know is refused before anything changes. The task script gives that user Modify
rights on `%ProgramData%\Vesper` (files the SYSTEM task wrote before stay writable).
Running the installer again with the box unticked goes back to the headless startup task. Display outputs there are borderless windows on the chosen monitor that
never take the keyboard or mouse (`docs/DISPLAY-OUTPUTS-PLAN.md`, stage 1b).

**Fonts.** Slide text is drawn with the fonts installed on the PC (and those in
`%ProgramData%\Vesper\fonts`). Install a church's fonts **for all users**: right-click the font
file, "Install for all users". A double click and "Install" puts the font in that user's own
font folder only (Windows 10 1809 and later). The server, running as SYSTEM, still finds
those: at start-up it also loads every user's own font folder. But a font installed for all
users is there for every program and account. A font added while the server runs is picked
up when the server restarts. Until then, slides that use it show the fallback font, and Oriel
lists it in the fonts notice.

A scheduled task rather than a Windows service: a service must answer the service control
manager, which `vesper.exe` doesn't do (yet), while a startup task runs any program headless.
The cost: Windows stops the task by ending the process, so the server gets no clean-shutdown
signal there (its documents are written as they change; the Site Manager and mDNS just don't
say goodbye). A real service is a later step.

Uninstalling stops and removes the task and the firewall rule and deletes the program folder;
**`%ProgramData%\Vesper` is kept** (the church's data).

`--data` defaults to `%ProgramData%\Vesper` on Windows, so `vesper.exe` run by hand from the
install folder uses the same data (stop the task first: `vesper-task.ps1 -Stop` in an
administrator PowerShell; it disables the task too, so `Enable-ScheduledTask Vesper` or the
installer starts it again).

## Vesper Oriel

```sh
packaging/oriel/build.sh linux      # .deb + .AppImage (needs the WebKitGTK dev packages)
packaging/oriel/build.sh windows    # NSIS installer, cross-built (MinGW-w64 + nsis)
```

Product name "Vesper Oriel", identifier `org.vesper.oriel`, program `vesper-oriel`. The Linux
`.deb` depends on WebKitGTK 4.1 and GTK 3 (added by Tauri's bundler); the AppImage carries them.
The Windows installer installs per machine (administrator prompt; `C:\Program Files\Vesper Oriel`,
Start menu entry for every account), so one install serves every Windows account at the church;
each account keeps its own settings (its app-data folder). Tauri's `installMode: "perMachine"`,
plus our hook `apps/oriel/src-tauri/windows/installer-hooks.nsh`: a per-user install of an
earlier test build under the installing account (`%LOCALAPPDATA%\Vesper Oriel`) is uninstalled
silently first, its settings kept; one under another account (elevated with a different
administrator's password) isn't seen and stays until that account removes it in Settings ▸ Apps.
It uses the WebView2 runtime that Windows 10 and 11 already have (it downloads it if missing). It is built
for `x86_64-pc-windows-gnu` like the server, so it carries `WebView2Loader.dll` next to
`vesper-oriel.exe` (Tauri's bundler adds it); the C runtimes are linked statically. The shell's
library is built as an `rlib` only: the template's `cdylib` (for Android/iOS) can't link for
the GNU target (too many exports).

## Vesper Site Manager

```sh
packaging/site-manager/build.sh linux      # .deb + .AppImage (needs the WebKitGTK dev packages)
packaging/site-manager/build.sh windows    # NSIS installer, cross-built (MinGW-w64 + nsis)
```

The app that looks after the site (`apps/site-manager`), built as Transept is, without any IDN
media. Product name "Vesper Site Manager", identifier `org.vesper.site-manager`, program and
Launcher product `vesper-site-manager`, its own version (0.1.0 to start). The setup's "Site
Manager" product, ticked by default for the roles with the server on a PC with a desktop
(`docs/LAUNCHER-PLAN.md` "Apps on a server"). Releases:
`scripts/release.sh site-manager <version>` (tag `site-manager-v<version>`).

**In a browser (`/admin/`):** the server's packages carry the same frontend. `build-deb.sh` and
`build-server.sh` run `npm run build -w site-manager` and copy `apps/site-manager/dist` into the
UI folder as `admin/` (`/usr/share/vesper/ui/admin`, `ui\admin`); the server serves that folder at
`/admin/` (`/admin` redirects there) and its page for musicians, `mix.html`, at `/mix/`. A server started from the repository without a UI folder uses
`apps/site-manager/dist` as it is. So the page a browser gets always matches the server's release;
the desktop app has its own version and updates.

## Vesper Transept

```sh
packaging/transept/build.sh linux      # .deb + .AppImage (needs the WebKitGTK dev packages)
packaging/transept/build.sh windows    # NSIS installer, cross-built (MinGW-w64 + nsis)
```

The livestream switcher's control app (`apps/transept`), built as Oriel is. Product name "Vesper
Transept", identifier `org.vesper.transept`, program `vesper-transept`, its own version (0.1.0 to
start). The Linux `.deb` depends on WebKitGTK (added by Tauri's bundler) and on GStreamer's
`gstreamer1.0-plugins-base`, `gstreamer1.0-plugins-good` and `gstreamer1.0-libav` (WebKitGTK
decodes the switcher's H.264 video with them; owner-approved libav), and recommends
`gstreamer1.0-plugins-bad`. The Windows installer installs per machine
(`C:\Program Files\Vesper Transept`), without hooks (Transept had no per-user test builds); it
carries `WebView2Loader.dll` beside `vesper-transept.exe` as Oriel's does. The Launcher installs,
updates and removes it as it does Oriel (product `vesper-transept`, the setup's "Transept"
product, ticked by no role by default).

## Vesper Cantor

```sh
packaging/cantor/build.sh linux      # .deb + .AppImage (needs the WebKitGTK dev packages)
packaging/cantor/build.sh windows    # NSIS installer, cross-built (MinGW-w64 + nsis)
```

The sound desk's control app (`apps/cantor`), built as Transept is. Users see it as **Cantor
Live** (window title, the app's name, the desktop entry's `Name`, the Windows Start menu and
desktop shortcuts, the Launcher's tile, release names); the family stays "Vesper Cantor". The
bundler's product name stays "Vesper Cantor" on purpose, with identifier `org.vesper.cantor` and
program `vesper-cantor`: Tauri derives the `.deb` package name (`vesper-cantor`, which the
Launcher looks for), the Windows install folder, the uninstall key and the upgrade check from
it, so changing it would break updates. The installer's hooks (`src-tauri/windows/hooks.nsh`)
rename the Start menu and desktop shortcuts to "Vesper Cantor Live.lnk"; Apps & features keeps the
product name. Its own version (0.1.0 to start). The Linux `.deb` depends on WebKitGTK (added by Tauri's bundler) and on GStreamer's
`gstreamer1.0-plugins-base` and `gstreamer1.0-plugins-good` (WebKitGTK plays and records sound
with them: the engineer's headphones and talkback). The Windows installer installs per machine
(`C:\Program Files\Vesper Cantor`) and carries `WebView2Loader.dll` beside `vesper-cantor.exe`
as Oriel's does. The Launcher installs, updates and removes it as it does Oriel (product
`vesper-cantor`, the setup's "Cantor" product, ticked by no role by default). Releases:
`scripts/release.sh cantor <version>` (tag `cantor-v<version>`).

### Stream Decks and MIDI controllers (Settings ▸ Controllers)

Oriel and Transept drive Stream Decks themselves (the `vesper-controllers` crate) over USB HID (the `hidapi` crate, pure Rust: hidraw on Linux,
the Windows HID API on Windows; no Elgato software, no libudev) and listens to MIDI inputs (the
`midir` crate: ALSA on Linux, WinMM on Windows). Windows needs nothing more. On Linux:

- **Stream Decks need a udev rule**, or only root can open them. The `.deb` installs it as
  `/usr/lib/udev/rules.d/60-vesper-oriel-streamdeck.rules`
  (`apps/oriel/src-tauri/linux/60-vesper-oriel-streamdeck.rules`, through `bundle.linux.deb.files`
  in `tauri.conf.json`) and reloads the rules after installing (`linux/postinst.sh`); Transept's
  `.deb` installs the same rule as `60-vesper-transept-streamdeck.rules` (its own file, so both
  packages can be installed). It gives the
  user signed in at the computer access to Elgato's devices (vendor `0fd9`, `TAG+="uaccess"`).
  With the **AppImage**, add the rule by hand once:

  ```sh
  sudo tee /etc/udev/rules.d/60-vesper-oriel-streamdeck.rules >/dev/null <<'RULES'
  SUBSYSTEM=="hidraw", ATTRS{idVendor}=="0fd9", TAG+="uaccess"
  SUBSYSTEM=="usb", ATTRS{idVendor}=="0fd9", TAG+="uaccess"
  RULES
  sudo udevadm control --reload-rules && sudo udevadm trigger
  ```

  then unplug the deck and plug it in again. Without the rule Settings ▸ Controllers says the deck
  was found but can't be opened.
- **MIDI** uses ALSA's sequencer: the `.deb` depends on `libasound2` (on Ubuntu 24.04 and later,
  `libasound2t64` provides it); desktop users can open `/dev/snd/seq` without anything else.

## Unsigned installers

Neither Windows installer is code-signed yet. Windows SmartScreen shows "Windows protected your
PC" the first time each one runs: click **More info**, then **Run anyway**. Browsers may also warn
about downloading an uncommon `.exe`. Signing needs a code-signing certificate (an owner
decision); until then hand the installers out from a place the church trusts, with their SHA-256
(`sha256sum packaging/out/*.exe`).

## Windows test checklist (for the owner)

Nobody can run Windows on the build machine; please try these on a Windows 10 or 11 PC and note
what fails (with `%ProgramData%\Vesper\logs\vesper.log` for the server).

Server (`vesper-server-<version>-setup.exe`):

1. Run the installer. SmartScreen warns (unsigned): More info → Run anyway. Accept UAC.
2. Task Scheduler → Task Scheduler Library → "Vesper": status Running, trigger "At system
   startup" repeating every minute, runs as SYSTEM. `icacls %ProgramData%\Vesper` lists only
   SYSTEM and Administrators (no Users). Oriel ▸ Screens ▸ Add output: display outputs are
   turned off.
3. `%ProgramData%\Vesper\logs\vesper.log` shows the server starting: the FFmpeg version line, the
   GPU adapter (D3D12 or Vulkan), no errors.
4. On the same PC, `http://localhost:5555/` in a browser shows the control UI.
5. From another PC on the LAN: Oriel's connect screen lists this server (mDNS), and pairing with
   the code from Vesper Site Manager (or `vesper-launcher site create`) works. If it isn't listed, connect by IP address and note it. No
   firewall prompt should appear (the installer's rule covers `vesper.exe`).
6. Show a slide on a screen sent over IDN Open Protocol (compatible with NDI®) and receive it on
   another machine.
7. Play a video (H.264 MP4) as a background: it plays smoothly (the log says whether decoding is
   on the GPU, D3D11VA, or in software).
8. Audio: Settings ▸ Audio lists the PC's sound cards; a video's sound plays on the chosen one
   (WASAPI). Check this again with nobody logged in (step 9).
9. Restart Windows and don't log in: from another PC the server is reachable again within a
   minute or two.
10. Log in and end `vesper.exe` in Task Manager (Details tab): it starts again within about a
    minute.
11. Run the same installer again (an upgrade): it replaces the files and the server runs again.
    Install once to another folder (say `D:\Vesper`): the next upgrade proposes that folder.
    Start `vesper.exe` by hand from the install folder, then upgrade: the installer ends it
    (no "Error opening file for writing").
12. Uninstall (Settings ▸ Apps ▸ Vesper Server): the task, the firewall rule and
    `C:\Program Files\Vesper` are gone; `%ProgramData%\Vesper` is still there.

Server with screens on this PC's monitors (a projector as the second monitor):

13. Run the installer again and tick **Show screens on this PC's monitors** on the Screens page.
    Task Scheduler ▸ "Vesper": trigger "At log on of <you>", runs as you, not as SYSTEM; the
    server is running now (no restart needed).
14. Oriel ▸ Screens ▸ a screen ▸ Add output ▸ System display: both monitors are listed
    ("Display 1 … main monitor", "Display 2"). Pick the projector, Apply: the screen fills the
    projector. Then the checks in `docs/DISPLAY-OUTPUTS-PLAN.md` ("Hardware test checklist,
    windows").
15. Sign out and in again: the server starts with your session, the screen comes back on the
    projector. Restart Windows and don't sign in: the server is not running (expected in this
    mode).
16. Run the installer again with the box unticked: the task is back to "At system startup" as
    SYSTEM.
17. Tick the box again for another account (the Screens page's account field, say a booth
    account), then run the installer once more from your own account: the page shows the booth
    account, and after the upgrade the task still runs "At log on of" the booth account.

PowerPoint import (any real deck with a chart or a table in it):

18. Without LibreOffice: Oriel ▸ Import ▸ PowerPoint / Keynote / Google Slides…, pick the
    `.pptx`: it comes in; the report names the chart / table as "left out" and says LibreOffice
    isn't installed. Text, pictures and backgrounds look like the deck.
19. Install LibreOffice (default folder), import the same deck again (no server restart): the
    chart / table now show as pictures in their places (the report: "drawn from the slide's
    picture", pictures by LibreOffice), and the slides' text is still editable. Also with the
    server running as SYSTEM (the default install) and with nobody logged in.
20. IDN's helpers in `vesper.exe` (an upgrade from a version that had `idn-plugin-host.exe`):
    the install folder has no `idn-plugin-host.exe` afterwards. Vesper Cantor | Live ▸ a
    channel's plugins ▸ Rescan, with a CLAP or VST3 plugin installed: it is listed, and Task
    Manager (Details, the "Command line" column) shows a second `vesper.exe` with
    `--idn-helper idn-plugin-host`; no console window opens, headless or with screens on this
    PC's monitors. Ending that process: the channel plays on dry and the plugin is back shortly.
21. Shaders before the start: upgrade a running server. `%ProgramData%\Vesper\logs\install.log`
    has a line `GPU: prepared in … s (exit 0)` before `stopped the running vesper.exe`; Task
    Scheduler has no "Vesper GPU" and the install folder no `next` afterwards. Then, whether the
    driver finds them from another folder: copy `C:\Program Files\Vesper` to `D:\Try`, and in a
    terminal run `vesper.exe prepare-gpu` in the first folder twice (the second time is much
    quicker) and once in `D:\Try`: as quick as the second time, the upgrade's preparing helps; as
    slow as the first, it doesn't (tell us).

Oriel (`Vesper Oriel_<version>_x64-setup.exe`):

1. Run the installer (SmartScreen: More info → Run anyway); it asks for an administrator and
   installs in `C:\Program Files\Vesper Oriel`.
2. Start "Vesper Oriel" from the Start menu: the window opens. Sign in as another (standard)
   account: "Vesper Oriel" is in its Start menu too and opens.
3. The connect screen lists the servers on the LAN; connect and pair; the library, slide grid
   and live view work; click a slide to go live.
4. Over an earlier per-user test install (`%LOCALAPPDATA%\Vesper Oriel`, same account): after
   the install it is gone (folder, Start menu entry, Settings ▸ Apps entry), only one
   "Vesper Oriel" is listed, and the saved servers are still there.
5. Uninstall from Settings ▸ Apps (as an administrator).

## Vesper Launcher

The Launcher (`docs/LAUNCHER-PLAN.md`) installs, updates and monitors the Vesper products on a
machine, acts on its role (presentation server, display box) and runs IDN's diagnostics.

**Linux:** its own package, `vesper-launcher`, which the server's package depends on; alone it
makes a display box or a control PC (`apt install ./vesper-launcher_*.deb`).
`vesper-launcher.service` runs as root (it installs packages with apt and starts and stops the
products' units), with `KillMode=process` so an install it started finishes even if the Launcher itself is
stopped meanwhile (the Launcher waits for that install at its next start). The package enables it on
first install and starts it on every install, upgrade and reinstall (an admin's disable is kept),
but never restarts it: an update from the site's channel restarts it through its self-update
helper (a transient `systemd-run` unit that installs, restarts, checks the new version and goes
back to the kept one when it doesn't come up); after an upgrade by hand, `systemctl restart
vesper-launcher`. The Launcher installs with `apt-get install -y -q --allow-downgrades --no-remove
-o Dpkg::Options::=--force-confdef -o Dpkg::Options::=--force-confold ./<package>.deb`
(plus `--no-install-recommends` for its own package, or a run that has it: the tray's libraries,
above)
(`DEBIAN_FRONTEND=noninteractive`, `NEEDRESTART_SUSPEND=1`): the system packages it needs come
along from the machine's repositories (apt's lists are refreshed once when one can't be found
or fetched), a rollback may install an older version, apt never removes a package (it stops and
the install fails with apt's reason), an edited `/etc/default/vesper` or
`/etc/vesper/launcher.json` is kept, and a changed default from the package is left beside it
as `*.dpkg-dist`. Revision 2 of the packages moved the Launcher out of
`vesper` (`Replaces`/`Breaks: vesper (<< 0.1.0-2)`): upgrading from revision 1 installs both.
The released revision 1 (`vesper_0.1.0-1`) has no Launcher, so such a machine is upgraded by hand once
(`apt install ./vesper_*.deb ./vesper-launcher_*.deb`); from then on the
Launcher updates it from the site's channel. `vesper` needs `vesper-launcher (>= 0.1.0)`, the
oldest Launcher it works with, never the Launcher's own newest version, so a server update never
waits for a Launcher update. When a product's package needs another product of the Launcher's at
a newer version than installed (its `Depends`), the Launcher downloads the newest one meeting it
from the channel and installs both in one apt run (refused, saying what it needs, when the
channel has none). Versions for the first release: the Launcher (and its tray) 0.1.1, every
other product 0.1.0.

**Products** come from `/etc/vesper/launcher.json` (the Launcher itself) and
`/etc/vesper/launcher.d/*.json`, one product per file, which each product's package installs (the
server's `vesper.json`: its units `vesper.service` and `vesper-display.service`); a product in the
main file wins over a file
with the same ID. A product file read at the Launcher's start: a product added by hand counts
after `systemctl restart vesper-launcher`. `/etc/vesper/update-keys/*.pub` adds trusted
signing keys.

**The IDN Node bundled before 0.2.0** (retired): Launchers before 0.2.0 came with IDN's
`idn-node`, `idn-session`, `idn` and `idn-display` (Linux: the `vesper-idn-node` package in
`/usr/lib/vesper-idn-node/`, recommended by the Launcher; Windows: `idn-node\` in the Launcher's
folder) and installed the Node's service when the machine became a display box. Since 0.2.0
nothing installs them: the Launcher's package no longer ships `launcher.d/vesper-idn-node.json`
(dpkg keeps the file on an upgraded machine as an obsolete conffile, so its Launcher still knows
the installed package), the Windows installer leaves an existing `idn-node\` folder and its
firewall rules as they are on upgrade (the uninstaller removes both), and Vesper Site Manager ▸ Devices no
longer brings in or offers the package. The Launcher no longer drives such a Node either (no
display box was set up with one: owner, 2026-11-29): the display box role always sets up Vesper
Mosaic.

**A server installed with apt.** The Launcher takes the version dpkg has installed as the
server's (also after an `apt install` by hand), and never offers or runs an update to the same
or an older version. To roll back automatically it needs the installed version's package: it
keeps every package it installs itself, and for a version installed outside it, it downloads
that version from the site's update channel when the channel has it, or uses apt's cached
download. Otherwise the outcome of a failed first update says so, and the version before is
installed again by hand (`apt install ./vesper_<version>_amd64.deb`). Upload the installed
version to Vesper Site Manager ▸ Devices before the first update to have the automatic rollback. `apt purge
vesper-launcher` removes `/var/lib/vesper-launcher` (its kept packages and site key), never
`/var/lib/vesper`.

**Joining the site.** On a machine with a desktop, the tray app opens the first-run wizard
(roles, the site's server, wait for approval). On a headless box, from a shell on it:

```sh
sudo vesper-launcher join 123456 --server main-server.local --role display
vesper-launcher join                 # the only server on the network; waits for an admin in Oriel
```

The code is the pairing code the site's server shows (Vesper Site Manager); without it the join waits
for an admin's approval in Vesper Site Manager (the pairing is named `Vesper Launcher – <machine>`).
`--role display` makes the box a display box: no Vesper server, Vesper Mosaic installed
and started, and joined to the site with a code the site's server makes for it (Linux;
`docs/MOSAIC-DISPLAY-PLAN.md` §7). The same over the local API: `POST /launcher/v1/setup/join`
`{"server", "code"}`, `PUT /launcher/v1/setup` `{"roles": ["display"]}`.

Where a machine stands, and leaving (every command: `docs/CLI.md`):

```sh
vesper-launcher status               # the site (or none), the role, each product's version and state
vesper-launcher site info --all      # the site's server and address, the keys held; other sites seen
sudo vesper-launcher leave           # asks first; --yes in a script
```

`leave` has the site's server remove the PC (with the machine's own Launcher key) and forgets the
machine's keys; a display box's Vesper Mosaic stops until the machine joins a site again.

**Diagnostics:** the window's "Diagnostics" (and the tray's) runs IDN's network checks (its
doctor library, in the Launcher's own process; no IDN program needed) and explains them, with the Launcher's status and "Copy report" (keys and tokens redacted);
`curl -s http://127.0.0.1:5556/launcher/v1/diagnostics` on a headless box.

**The Launcher's window** is a page of Oriel's web build (`apps/oriel/launcher.html`,
`src/launcher/`: its second entry, after Oriel), not part of the Launcher's binary: a
plain `cargo build` or `cargo test` needs no npm. The Launcher's local API serves it at `/` (the
window) and `/tray` (the tray's flyout, the same page) from its UI folder: `launcher.html` and
`assets/` (`GET /assets/…`, nothing outside the folder). The packages install only that page's
files, listed from the build's manifest by `apps/oriel/scripts/page-files.mjs`: the .deb in
`/usr/share/vesper-launcher/ui/`, the Windows installer in `ui\` next to `vesper-launcher.exe`
(replaced as a whole on upgrade). Without them (a broken install, a development build) `/` is a
short page saying the window isn't installed and to reinstall the Launcher. For development:
`npm run build` in `apps/oriel`, then `vesper-launcher --ui-dir apps/oriel/dist` (or
`VESPER_LAUNCHER_UI_DIR`, or `"uiDir"` in the configuration). The page runs only its own
scripts (CSP `script-src 'self'`) and is never framed.

**Tray app** (`apps/launcher-tray`, Tauri, excluded from the workspace like Oriel's shell): a
tray icon in the Launcher's status colour, "Open", "Diagnostics" and "Quit", and a window showing
the Launcher's own page (`http://127.0.0.1:5556/`). Linux: `/usr/bin/vesper-launcher-tray` in the
`vesper-launcher` package (its libraries, WebKitGTK 4.1 and `libayatana-appindicator3-1`, recommended),
started at every log-in by `/etc/xdg/autostart`. Build it with
`cargo build --release` in `apps/launcher-tray/src-tauri` (build-deb.sh does). Screenshots of the
window and the flyout: `node apps/launcher-tray/shots.mjs <folder>` after `npm run build` in
`apps/oriel` (it serves the built page with a stand-in for the Launcher's API).

**Windows** (`packaging/windows/build-launcher.sh`, cross-built like the server):
`vesper-launcher-<version>-setup.exe` (NSIS, administrator) installs `vesper-launcher.exe`, its
window (`ui\`), the tray `vesper-launcher-tray.exe` (with `WebView2Loader.dll`) and
`launcher-task.ps1` into
`C:\Program Files\Vesper Launcher` (no IDN Node since 0.2.0) and [Vesper Camera](#vesper-camera) into
its `camera\`; registers the
scheduled task **"Vesper Launcher"** (SYSTEM, at startup, started again every minute, `--config
%ProgramData%\Vesper Launcher\launcher.json`); writes that configuration if missing (the Launcher
itself, `"install": {"kind": "nsis", "task": "Vesper Launcher"}`); makes `%ProgramData%\Vesper
Launcher` SYSTEM- and Administrators-only (the site's key is there); starts the tray at every
sign-in (HKLM `Run`); creates the local group `idn` (the Vesper programs on the machine share its
IDN Node with it) and adds the person signed in at the console (not the installer's own account:
an administrator's under UAC, SYSTEM's for a silent self-update), as the server's installer does;
adds the firewall rule "Vesper Launcher" (inbound, the program `vesper-launcher.exe`, every
profile): on a PC without a Vesper server the Launcher hosts the IDN Node of the PC's link in its
own process, and the apps' IDN media, discovery and the site's time come in through it (its
window, local API and the apps' proxy listen on 127.0.0.1 only). An upgrade ends
the Launcher, the trays, Vesper Camera's program and any program running from an `idn-node\` folder an earlier version
installed (left in place, with its "Vesper IDN Node" firewall rules), waiting up to 30 s for them
to exit (the installer fails, exit code 2, and starts the old Launcher again when one doesn't), and starts the Launcher and
the trays again, the trays in the sessions of the users who ran them (a one-time task as that
user). Before it writes the configuration, the installer makes the state folder safe
(`launcher-task.ps1 -Secure`): links in it are removed, a file another user owns (Users may
create folders under ProgramData before the Launcher is installed) is renamed `<name>.untrusted`
and never loaded, and everything is given to Administrators. The server's installer makes
`launcher.d` SYSTEM- and Administrators-only too. The server's installer adds the server as a
product (`launcher.d\vesper.json`, its task "Vesper"). A display box on Windows runs Vesper Mosaic
in a signed-in session (its installer's logon task, below): set the PC to sign in
automatically. Uninstalling removes an earlier version's leftover `idn-node\` folder and its
firewall rules, the task, the `Run` value,
and keeps `%ProgramData%\Vesper Launcher`. The Launcher's self-update on Windows runs the new setup
silently from the one-time task "Vesper Launcher Update" (SYSTEM) and goes back to the kept one
when the new Launcher doesn't answer. Not tested on a Windows PC yet (cross-built, imports checked;
see the checklist below).

Windows checklist (Launcher):

1. Run `vesper-launcher-<version>-setup.exe` (SmartScreen: More info → Run anyway). Task Scheduler
   ▸ "Vesper Launcher": running as SYSTEM, at startup, repeating every minute.
   `http://127.0.0.1:5556/` in a browser shows the Launcher's window.
2. Sign out and in: the tray icon appears and opens the first-run wizard.
3. Diagnostics (tray menu): IDN's network checks run and are explained (problems open with their
   fix, fine groups collapsed); "Copy report" copies text. `net localgroup idn` lists the
   user signed in at the PC (also after a silent install). Windows Defender Firewall ▸ Inbound
   rules has "Vesper Launcher" for `vesper-launcher.exe`.
4. Choose "Display box": it installs Vesper Mosaic and enables its logon task
   (`docs/MOSAIC-WINDOWS-TEST.md`, part 3); the role's note asks for the automatic sign-in.
5. Upload a newer signed Launcher setup to Vesper Site Manager ▸ Devices and update it from Oriel: the Launcher
   restarts on the new version (its window shows it); with a broken one, it goes back.
6. Uninstall: the task, the tray's `Run` value, the firewall rules ("Vesper Launcher" and an
   earlier version's "Vesper IDN Node") and the program folder (with an earlier version's
   `idn-node\`) are gone; `%ProgramData%\Vesper Launcher` stays.

### Vesper Camera

The switch "Vesper Camera" on the Launcher's Home makes the PC show one of the site's pictures as a
webcam in Zoom, Teams and web browsers: picture only, no sound (`crates/vesper-launcher/src/camera.rs`
is the service's part, `apps/launcher-tray/src-tauri/src/camera.rs` the tray's, which runs the
program in the signed-in person's session). The camera is IDN's program `idn-display SOURCE
--virtual-camera`.

- `packaging/vesper-camera.sh linux-x64|windows-x64 [--no-build]` builds it from the **pinned IDN
  release** (as `packaging/idn-helpers.sh` builds `idn-codec`, in the same build folder), and for
  Windows the camera's media source `idn_camera.dll` (IDN's `idn-camera-source`). Neither links
  FFmpeg: the script stops if a release does. Both package builds call it.
- The camera's name and class id are in **`packaging/vesper-camera.env`** only; the script gives them
  to IDN's build (`IDN_CAMERA_NAME`, `IDN_CAMERA_CLSID`), so Vesper's camera stands beside another
  product's on the same PC. On Linux the name is the kernel module's `card_label`.
- **Windows 11** (build 22000 and later): `camera\idn-display.exe` and `camera\idn_camera.dll` in the
  Launcher's folder. The installer registers the DLL (`regsvr32 /s`, elevated) and the uninstaller
  unregisters it. One that Windows' camera service still holds is moved aside and deleted at the
  next restart. On an older Windows the Launcher says that the camera needs Windows 11.
- **Linux**: `/usr/lib/vesper-launcher/idn-display`, and the kernel module `v4l2loopback`, which the
  Launcher's service sets up when the switch is first turned on: it writes
  `/etc/modprobe.d/vesper-camera.conf` (`video_nr=61 exclusive_caps=1 card_label="Vesper Camera"`) and
  `/etc/modules-load.d/vesper-camera.conf`, installs `v4l2loopback-dkms` with apt when the running
  kernel has no such module (with the kernel's headers when they are missing) and loads it. With
  Secure Boot the PC's owner has to allow the module's key once (`mokutil --import`): the Launcher
  shows the steps. Removing the package removes the two files; `v4l2loopback-dkms` stays.

## Vesper Mosaic for Windows

The display box program on Windows (`docs/MOSAIC-DISPLAY-PLAN.md` §2, §10; Linux is the
recommended display box). Built like the server, cross-compiled on Linux:

```sh
packaging/windows/build-mosaic-display.sh              # packaging/out/vesper-mosaic-display-<version>-setup.exe
packaging/windows/build-mosaic-display.sh --no-build   # pack what is built
packaging/windows/build-mosaic-display.sh --fake-stage # stand-in files: checks the installer script compiles
```

Only the FFmpeg DLLs the program imports (and the ones those import) are shipped, from the same
pinned LGPL build as the server's (`fetch-ffmpeg.sh`, owner decision 4: decoders only); the
script refuses a DLL that is neither shipped nor Windows' own, and a GPL build.

**What the installer does** (`vesper-mosaic-display-<version>-setup.exe`, NSIS, needs
administrator): installs `vesper-mosaic-display.exe` (a Windows program: no console window),
the DLLs, `vesper-mosaic-display-task.ps1` and `licenses\` into
`C:\Program Files\Vesper Mosaic Display`; one firewall program rule "Vesper Mosaic Display" (the
box API on 5557, IDN receiving, discovery, site time); `%ProgramData%\Vesper Mosaic Display`
for SYSTEM, Administrators and the display account only (the rights on the folder, everything in
it inheriting them, checked afterwards); the local group `idn` with the display account in it; the
scheduled task **"Vesper Mosaic Display"** at the display account's logon, in its session
(`run --displays window --log-file %ProgramData%\Vesper Mosaic Display\logs\vesper-mosaic-display.log`),
started again every minute; the Start menu folder "Vesper Mosaic" (diagnostics: the box's
`GET diagnostics` on 127.0.0.1:5558 in the browser; the log folder); and
`%ProgramData%\Vesper Launcher\launcher.d\vesper-mosaic-display.json` for the Launcher. Windows
shows no picture from a service, so the PC must **sign in to the display account
automatically**: the installer's "Display account" page and finish page say so and open
Windows' own setting (`netplwiz`); nothing asks for or keeps a password. The display account is
`/USER=<account>` (silent), else the existing task's, else the account Windows signs in to
automatically, else the one signed in now; none of them: the installer ends with exit code 2.
An upgrade keeps a disabled task (the Launcher's display role off) disabled, and replaces the
program the way the server's installer does (stop with its own task script and wait, check, then
write every file checked: "Upgrades: stop, wait, check, log" above), with its install log in
`%ProgramData%\Vesper Mosaic Display\logs\install.log`. While it runs the
box keeps Windows awake (no sleep; no display power-off or screen saver while a screen is meant
to be on: with every screen switched off, Windows' own display-off time blanks them). Uninstalling keeps the
state folder. The Launcher's display box role installs it, hands it the machine ID
(`launcher\launcher-machine-id` in its state folder: a subfolder SYSTEM alone writes, the
display account reads; Administrators own the state folder and the display account can't
delete or replace it) and enables its task. The owner's test:
`docs/MOSAIC-WINDOWS-TEST.md`.

## Releases

Releases live on GitHub (`github.com/ADC-Industries/Vesper`, its Releases page), one release line
per product told apart by the tag's prefix:

| Product | Tag | Assets (signed product, platform) |
|---|---|---|
| Vesper server | `server-v<version>` | `vesper_<version>-<rev>_amd64.deb` (`vesper`, `linux-x86_64`), `vesper-server-<version>-setup.exe` (`vesper`, `windows-x86_64`) |
| Vesper Launcher | `launcher-v<version>` | `vesper-launcher_…deb` (`vesper-launcher`, `linux-x86_64`; with the tray since 0.2.0's `vesper-launcher-tray_…deb`, a retired product: listed, never offered), `vesper-launcher-<version>-setup.exe` (`vesper-launcher`, `windows-x86_64`) |
| Vesper Oriel | `oriel-v<version>` | `vesper-oriel_<version>_amd64.deb` (`vesper-oriel`, `linux-x86_64`), `…_amd64.AppImage` (`linux-x86_64-appimage`, to download by hand), `…_x64-setup.exe` (`windows-x86_64`) |
| Vesper Site Manager | `site-manager-v<version>` | `vesper-site-manager_<version>_amd64.deb` (`vesper-site-manager`, `linux-x86_64`), `…_amd64.AppImage` (`linux-x86_64-appimage`, to download by hand), `…_x64-setup.exe` (`windows-x86_64`) |
| Vesper Transept | `transept-v<version>` | `vesper-transept_<version>_amd64.deb` (`vesper-transept`, `linux-x86_64`), `…_amd64.AppImage` (`linux-x86_64-appimage`, to download by hand), `…_x64-setup.exe` (`windows-x86_64`) |
| Vesper Cantor | `cantor-v<version>` | `vesper-cantor_<version>_amd64.deb` (`vesper-cantor`, `linux-x86_64`), `…_amd64.AppImage` (`linux-x86_64-appimage`, to download by hand), `…_x64-setup.exe` (`windows-x86_64`) |
| Vesper Mosaic | `mosaic-display-v<version>` | `vesper-mosaic-display_<version>-<rev>_amd64.deb` (`vesper-mosaic-display`, `linux-x86_64`), `vesper-mosaic-display-<version>-setup.exe` (`vesper-mosaic-display`, `windows-x86_64`) |

A normal release is the **stable** channel, a GitHub pre-release the **beta** channel. Every asset
has its minisign signature beside it (`<file>.minisig`), made with the **automation key**
(A05D75D53CB6819A, public half `packaging/keys/vesper-automation.pub`, compiled into the
Launcher's and the server's trusted keys) and the trusted comment the Launcher checks:
`vesper-package product=<product> version=<version> platform=<platform>`. A version with a `~`
(a Debian pre-release, `0.3.0~beta1`) is spelled with `-` in its tag (`server-v0.3.0-beta1`),
and its file is published with `.` (`vesper_0.3.0.beta1-2_amd64.deb`): GitHub renames
an asset with a `~` (or a space) in its name, and the checkers find files by the manifest's names,
so `scripts/release.sh` publishes GitHub's spelling and refuses any other name GitHub would change.
Each release also has `manifest.json`: the product, version and channel, and per
asset its signed product, platform, file name, size and SHA-256.

**Making a release** (on the build machine that holds the automation key):

```sh
scripts/release.sh server 0.2.0 --dry-run    # build, sign, write the manifest, print the gh command
scripts/release.sh server 0.2.0              # the same, then publish (gh release create)
scripts/release.sh oriel 0.2.0 --beta        # a beta: a GitHub pre-release
scripts/release.sh launcher 0.2.0 --no-build   # packages already in packaging/out/
```

The version must be what the product's sources say (`crates/vesper-server/Cargo.toml`,
`crates/vesper-launcher/Cargo.toml`, `apps/oriel/src-tauri/tauri.conf.json`): change it there
first. The `idn-node-v…` line of earlier releases (the bundled IDN Node, `vesper-idn-node`) is
retired: no more releases, and the checkers ignore its tags. The script builds with the scripts above
(`--no-build` takes what is in `packaging/out/`, the newest revision of each `.deb`), signs each
asset with `minisign -S -s ~/.config/vesper-release/vesper-automation.key` (another key with
`VESPER_RELEASE_KEY`; only its path is passed to minisign, nothing reads, prints or copies it),
checks every signature against the public key, writes the manifest, puts the release together in
`packaging/out/release/<tag>/` and publishes it with `gh release create <tag> [--prerelease]`
(another repository with `VESPER_RELEASE_REPO`). GitHub makes the tag on the repository's default
branch: publish the code first. An existing tag is refused. The Launcher's packages start on the
channel they were built for (`launcher.json`'s `github.channel`, from `VESPER_RELEASE_CHANNEL`,
which the script sets): a Launcher release checks it before signing (the `.deb`'s
`/etc/vesper/launcher.json`; for the Windows installer, the `<installer>.channel` file
`build-launcher.sh` writes beside it) and refuses packages built for the other channel, for
example a beta-built `.deb` left by a beta server release, or packages built by hand without
`VESPER_RELEASE_CHANNEL=beta` for `--beta --no-build`. The server takes the same variable at
compile time: a server built with `VESPER_RELEASE_CHANNEL=beta` starts its "Releases from GitHub"
on beta (until an admin saves a choice), so a beta's site brings betas into its channel.

**How releases reach the machines.** The church's Vesper server checks the repository every 6
hours and brings the newest release of each product its machines run into the site's update
channel, signature checked (Vesper Site Manager ▸ Devices ▸ "Releases from GitHub": on/off, stable or
beta, how often, the repository); installing stays an admin's action. A Launcher with no church
server checks GitHub itself (`"github"` in `launcher.json`, `docs/LAUNCHER-PLAN.md`, "Releases
from GitHub"). "Add app" (the Launcher's window, or Oriel's "Add app to <machine>…") installs a
product a machine doesn't have yet from the channel or GitHub. A site without internet keeps
uploading the release's files (the package and its `.minisig`) in Vesper Site Manager ▸ Devices.

## Licences

- Vesper and Oriel: MIT OR Apache-2.0 (`COPYRIGHT`, `LICENSE-MIT`, `LICENSE-APACHE`), installed
  in `/usr/share/doc/vesper/` and `licenses\` on Windows.
- IDN Open Protocol (compatible with NDI®): MIT OR Apache-2.0, compiled in. NDI® is a registered
  trademark of Vizrt NDI AB; neither this project nor the library is affiliated with or endorsed
  by Vizrt.
- FFmpeg: LGPL. On Linux the server's is Ubuntu's, a dependency we don't ship; IDN's helper
  programs carry BtbN's unmodified LGPL-only shared libraries and `ffmpeg`/`ffprobe` in
  `/usr/lib/vesper/idn/`, with `/usr/share/doc/vesper/FFMPEG-LICENSE.txt` and
  `FFMPEG-NOTICE.txt`. On Windows we ship its unmodified LGPL-only DLLs (and, for IDN's helpers,
  `ffmpeg.exe` and `ffprobe.exe`), linked dynamically and replaceable, with the LGPL text
  (`licenses\FFMPEG-LICENSE.txt`) and `licenses\FFMPEG-NOTICE.txt` (which build, where its source
  is, the offer to provide it). No GPL or non-free FFmpeg components are shipped.
- `idn-codec` (IDN's helper program, built from the pinned IDN release): MIT OR Apache-2.0
  (© ADC Industries), shipped as its own program; FFmpeg dynamically.
- Oriel's controller support: `hidapi` (MIT), `midir` (MIT), `ab_glyph` (Apache-2.0), `wuff`
  (MIT) and `image` (MIT OR Apache-2.0), compiled in; key labels are drawn in Inter (SIL Open
  Font License, the font Oriel's web build already ships).
- rclone v1.76.1 (cloud backup): MIT (© Nick Craig-Wood), shipped unchanged as its own program
  beside the server, with `RCLONE-NOTICE.txt` ([Cloud backup: rclone](#cloud-backup-rclone)).
- mimalloc (the server's Rust allocator, cargo feature `mimalloc`, off by default; only in builds that turn it on): MIT
  (© Microsoft Corporation), its C source compiled in statically on Linux and Windows by the
  `mimalloc` crate (MIT); no runtime file, nothing for the installers to ship besides the
  notice in `COPYRIGHT`.
- whisper.cpp (live captions): MIT, compiled in; the speech models it downloads are whisper.cpp's
  conversions of OpenAI's Whisper models (MIT).
- candle and Hugging Face `tokenizers` (machine translation): MIT OR Apache-2.0 / Apache-2.0,
  compiled in; the OPUS-MT models it downloads are Helsinki-NLP's, each under the licence its model
  card gives (Apache-2.0 or CC-BY-4.0; Settings ▸ Translation shows each pair's licence and
  attribution).
- Bible translations: public domain texts (see [Bible translations](#bible-translations)), their
  sources listed in `SCRIPTURE-SOURCES.txt`.
- The IDN Node programs bundled before 0.2.0 (`vesper-idn-node`, the Launcher's `idn-node\` on
  Windows; retired, no longer built or shipped): IDN
  Open Protocol, MIT OR Apache-2.0 (© ADC Industries), no GPL and no FFmpeg; on Linux they use
  the system's ALSA (LGPL-2.1) dynamically. They ship IDN's licence texts, a notice and
  `THIRD-PARTY-CRATES.txt` (every crate compiled in, with its licence expression, from `cargo
  metadata`). Some are not MIT/Apache (BSD-2/3-Clause, ISC, Unlicense, Zlib, Unicode-3.0,
  CDLA-Permissive-2.0, BSL-1.0; the list names them); their full licence texts aren't gathered
  into the packages yet (cargo-about or cargo-deny would; neither is installed on the build
  machine). `dxcompiler.dll` isn't shipped on Windows (wgpu falls back to FXC).
- The Rust crates compiled into Vesper itself keep their own permissive licences; a generated
  list of them for the packages is still to come.
