#!/usr/bin/env bash
# Builds Vesper's Debian packages (Ubuntu LTS, amd64) into packaging/out/:
#
#   vesper_<version>-<rev>_amd64.deb                the server (needs vesper-launcher)
#   vesper-launcher_<version>-<rev>_amd64.deb       the Vesper Launcher service, alone on a
#                                                   machine without a server (a display box,
#                                                   an Oriel control PC), and its tray icon and
#                                                   window (desktops, started at every log-in;
#                                                   its libraries recommended). Until 0.2.0 the
#                                                   tray had its own vesper-launcher-tray
#                                                   package, which this one replaces.
#   vesper-mosaic-display_<version>-<rev>_amd64.deb Vesper Mosaic, the program on a
#                                                   Mosaic display box (its own release line)
#
# The server's package carries IDN's helper programs in /usr/lib/vesper/idn/ (idn-codec, built
# from the pinned IDN release, and FFmpeg's ffmpeg and ffprobe with FFmpeg's LGPL libraries:
# packaging/idn-helpers.sh), IDN's programs folder; the server itself keeps Ubuntu's FFmpeg.
#
# No IDN Node package (0.2.0 and later): the server hosts the machine's IDN Node in its own
# process (docs/MOSAIC-DISPLAY-PLAN.md §6a). Machines that have the vesper-idn-node package of
# an earlier release keep it until the display box migration removes it.
#
#   packaging/linux/build-deb.sh [--no-build] [--only vesper-mosaic-display]
#
# --only vesper-mosaic-display builds and packages that package alone (it needs nothing of the
# others' builds).
#
# --no-build packages what is already built: the binaries in $CARGO_TARGET_DIR/release (default
# target/).
# The ProPresenter 7 schemas the build needs come from scripts/fetch-propresenter-proto.sh.
# The bundled Bible translations come from scripts/fetch-scripture.sh ($CARGO_TARGET_DIR/scripture,
# or $VESPER_SCRIPTURE_DIR): run when building, else they must be there already.
# The packages are built for the Ubuntu release they are built on: their library dependencies
# (FFmpeg's sonames above all) come from this machine through dpkg-shlibdeps.
# Needs: cargo, npm, dpkg-dev (dpkg-shlibdeps), the build dependencies in docs/PACKAGING.md, and
# for the tray WebKitGTK 4.1 and libayatana-appindicator3-dev.
set -euo pipefail
umask 022

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
here="$root/packaging/linux"
target_dir="${CARGO_TARGET_DIR:-$root/target}"
build=1
only=""
while [[ $# -gt 0 ]]; do
  case "$1" in
    --no-build) build=0 ;;
    --only) only="${2:-}"; shift ;;
    *) echo "unknown option: $1" >&2; exit 2 ;;
  esac
  shift
done
case "$only" in
  ""|vesper-mosaic-display) ;;
  *) echo "--only: only vesper-mosaic-display is built alone" >&2; exit 2 ;;
esac

version="$(sed -n 's/^version = "\(.*\)"/\1/p' "$root/crates/vesper-server/Cargo.toml" | head -n1)"
launcher_version="$(sed -n 's/^version = "\(.*\)"/\1/p' "$root/crates/vesper-launcher/Cargo.toml" | head -n1)"
mosaic_version="$(sed -n 's/^version = "\(.*\)"/\1/p' "$root/crates/vesper-mosaic-display/Cargo.toml" | head -n1)"
mosaic_revision="${VESPER_MOSAIC_DEB_REVISION:-1}"
# Revision 2: the Launcher moved out of the server's package into its own.
revision="${VESPER_DEB_REVISION:-2}"
# The oldest Launcher the server's package works with (what it needs of the Launcher: its
# launcher.d product file), not the Launcher's own current version: a server update from the
# site's channel must never need the Launcher's newest package (the Launcher installs one
# product at a time; it installs a needed product's package with it when the bound is raised).
# Raise it only when the server needs something a newer Launcher brings.
min_launcher="0.1.0"
arch="$(dpkg --print-architecture)"
# Reproducible timestamps: the last commit's time.
export SOURCE_DATE_EPOCH="${SOURCE_DATE_EPOCH:-$(git -C "$root" log -1 --format=%ct)}"

if [[ $build == 1 ]]; then
  (cd "$root" && cargo build --release --locked -p vesper-mosaic-display --bin vesper-mosaic-display)
fi
if [[ $build == 1 && -z $only ]]; then
  # The ProPresenter 7 schemas the server's importer is built from (not in the repository).
  "$root/scripts/fetch-propresenter-proto.sh"
  # YouVersion Platform's app key from this machine's private file, if any (never printed).
  source "$root/packaging/youversion-key.sh"
  # (IDN's plugin host for Vesper Cantor's desk is vesper itself: `vesper --idn-helper
  # idn-plugin-host`, crates/vesper-idn-host/src/helpers.rs.)
  (cd "$root" && cargo build --release --locked -p vesper-server --bin vesper -p vesper-launcher --bin vesper-launcher)
  # (The tray is its own workspace: built into the same target folder, where it is looked for.)
  (cd "$root/apps/launcher-tray/src-tauri" && cargo build --release --locked --target-dir "$target_dir")
  { [[ -d "$root/node_modules" ]] || (cd "$root" && npm ci --prefer-offline); } && (cd "$root/apps/oriel" && npm run build) && (cd "$root/apps/site-manager" && npm run build)
  [[ -n "${VESPER_SCRIPTURE_DIR:-}" ]] || "$root/scripts/fetch-scripture.sh"
fi
# IDN's helper programs (idn-codec with FFmpeg's libraries, ffmpeg, ffprobe): built and staged
# by their own script (its own target folder: IDN's lock, the FFmpeg it ships with).
if [[ -z $only ]]; then
  helpers_args=(linux-x64)
  [[ $build == 1 ]] || helpers_args+=(--no-build)
  helpers="$("$root/packaging/idn-helpers.sh" "${helpers_args[@]}")"
  # Vesper Camera's program, for the Launcher's package.
  camera="$("$root/packaging/vesper-camera.sh" "${helpers_args[@]}" | tail -n1)"
fi
bin="$target_dir/release/vesper"
launcher="$target_dir/release/vesper-launcher"
tray="$target_dir/release/vesper-launcher-tray"
ui="$root/apps/oriel/dist"
# Vesper Site Manager for a browser: the UI's admin folder, served at /admin/.
site_manager="$root/apps/site-manager/dist"
scripture="${VESPER_SCRIPTURE_DIR:-$target_dir/scripture}"
mosaic="$target_dir/release/vesper-mosaic-display"
# rclone, which IDN's cloud backup runs: rclone's official release, checked against the file IDN
# pins (packaging/fetch-rclone.sh refuses anything else). Never built, never stripped.
if [[ -z $only ]]; then
  case "$arch" in
    amd64) rclone="$("$root/packaging/fetch-rclone.sh" linux-amd64)" ;;
    *) echo "no pinned rclone for $arch (packaging/fetch-rclone.sh)" >&2; exit 1 ;;
  esac
fi
[[ -x "$mosaic" ]] || { echo "missing $mosaic (build first)" >&2; exit 1; }
if [[ -z $only ]]; then
  for f in "$bin" "$launcher" "$tray"; do
    [[ -x "$f" ]] || { echo "missing $f (build first)" >&2; exit 1; }
  done
  [[ -f "$ui/index.html" && -f "$ui/launcher.html" ]] || { echo "missing $ui (npm run build in apps/oriel)" >&2; exit 1; }
  [[ -f "$site_manager/index.html" ]] || { echo "missing $site_manager (npm run build in apps/site-manager)" >&2; exit 1; }
  compgen -G "$scripture/*.vbible" > /dev/null \
    || { echo "no Bible translations in $scripture (scripts/fetch-scripture.sh)" >&2; exit 1; }
fi

out="$root/packaging/out"
work="$out/deb"
rm -rf -- "$work"
mkdir -p "$work"

# The library dependencies of a package's programs (ldd → owning packages, with minimum
# versions from their symbols files). dpkg-shlibdeps wants a debian/control next to it.
shlibs() {
  local s="$work/shlibdeps" r
  rm -rf -- "$s"
  mkdir -p "$s/debian"
  printf 'Source: vesper\n\nPackage: vesper\nArchitecture: any\n' > "$s/debian/control"
  r="$(cd "$s" && dpkg-shlibdeps -O "$@" 2>/dev/null | sed -n 's/^shlibs:Depends=//p')"
  rm -rf -- "$s"
  [[ -n "$r" ]] || { echo "dpkg-shlibdeps found no dependencies for $*" >&2; exit 1; }
  printf '%s' "$r"
}

# Finishes a staged package $1 into the .deb $2: its control file (stdin, ending with the
# Description; Installed-Size added), md5sums, timestamps.
finish() {
  local pkg="$1" deb="$2" size control
  size="$(du -sk --exclude=DEBIAN "$pkg" | cut -f1)"
  control="$(cat)"
  {
    printf '%s\n' "$control" | sed '/^Description:/,$d'
    echo "Installed-Size: ${size}"
    printf '%s\n' "$control" | sed -n '/^Description:/,$p'
  } > "$pkg/DEBIAN/control"
  chmod -R u=rwX,go=rX "$pkg"
  (cd "$pkg" && find . -path ./DEBIAN -prune -o -type f -printf '%P\0' | LC_ALL=C sort -z | xargs -0 -r md5sum > DEBIAN/md5sums)
  find "$pkg" -exec touch -h -d "@$SOURCE_DATE_EPOCH" {} +
  dpkg-deb --root-owner-group -Zxz --build "$pkg" "$deb" >/dev/null
  rm -rf -- "$pkg"
  echo "$deb"
}

# ---- vesper-mosaic-display: the display box program ------------------------------------------
pkg="$work/vesper-mosaic-display"
mkdir -p "$pkg/DEBIAN"
install -D -m 0755 "$mosaic" "$pkg/usr/bin/vesper-mosaic-display"
strip --strip-unneeded "$pkg/usr/bin/vesper-mosaic-display"
install -D -m 0644 "$here/vesper-mosaic-display.service" "$pkg/usr/lib/systemd/system/vesper-mosaic-display.service"
install -D -m 0644 "$here/vesper-mosaic-display.sysusers" "$pkg/usr/lib/sysusers.d/vesper-mosaic-display.conf"
install -D -m 0644 "$here/idn-node.tmpfiles" "$pkg/usr/lib/tmpfiles.d/vesper-mosaic-display.conf"
mdoc="$pkg/usr/share/doc/vesper-mosaic-display"
install -D -m 0644 "$root/COPYRIGHT" "$mdoc/copyright"
install -m 0644 "$root/LICENSE-MIT" "$root/LICENSE-APACHE" "$mdoc/"
install -m 0644 "$here/vesper-mosaic-display.README" "$mdoc/README"
for s in postinst prerm postrm; do install -m 0755 "$here/debian/vesper-mosaic-display.$s" "$pkg/DEBIAN/$s"; done
# The Launcher's product file: updates through the site's channel, health check, rollback.
install -D -m 0644 "$here/launcher.d/vesper-mosaic-display.json" "$pkg/etc/vesper/launcher.d/vesper-mosaic-display.json"
printf '%s\n' /etc/vesper/launcher.d/vesper-mosaic-display.json > "$pkg/DEBIAN/conffiles"
deps="$(shlibs "$pkg/usr/bin/vesper-mosaic-display")"
# Loaded at run time, so invisible to ldd: the Vulkan loader and Mesa's drivers (wgpu) and the
# VA-API drivers (H.264 / HEVC cameras decoded through the system FFmpeg, whose libraries
# dpkg-shlibdeps finds: decoders only, from apt); a font for the identify label and the test
# patterns' captions (fontconfig finds it at run time).
finish "$pkg" "$out/vesper-mosaic-display_${mosaic_version}-${mosaic_revision}_${arch}.deb" <<EOF
Package: vesper-mosaic-display
Version: ${mosaic_version}-${mosaic_revision}
Architecture: ${arch}
Maintainer: Dylan Charpentier <info@adcnetwork.org>
Depends: ${deps}, libvulkan1, mesa-vulkan-drivers, mesa-va-drivers, fonts-dejavu-core, systemd, init-system-helpers
Recommends: intel-media-va-driver, vesper-launcher
Section: video
Priority: optional
Description: Vesper Mosaic (the program on a Mosaic display box)
 Shows the site's sources (IDN Open Protocol, compatible with NDI®) full screen
 on this box's displays with kernel mode setting, without a desktop, and keeps
 showing them while the site's server is away. The site's Vesper server manages
 its screens (Oriel > Screens) through the box's API on port 5557. The machine's
 IDN Node runs inside it (the box's site membership).
 .
 Runs as vesper-mosaic-display.service, which the Vesper Launcher's display box
 role enables.
EOF
if [[ -n $only ]]; then
  rmdir "$work" 2>/dev/null || true
  exit 0
fi

# ---- vesper: the server ---------------------------------------------------------------------
pkg="$work/vesper"
mkdir -p "$pkg/DEBIAN"
install -D -m 0755 "$bin" "$pkg/usr/bin/vesper"
strip --strip-unneeded "$pkg/usr/bin/vesper"
# (No /usr/bin/idn-plugin-host any more: Vesper Cantor's plugin host is vesper itself, and dpkg
# removes the file an earlier package installed.)
# rclone for cloud backup, unchanged (IDN checks its SHA-256 before each start): in Vesper's own
# folder, not /usr/bin (Ubuntu's rclone package has that name); the units name it to IDN
# (IDN_RCLONE).
install -D -m 0755 "$rclone" "$pkg/usr/lib/vesper/rclone"
# IDN's programs folder (the server sets it: /usr/lib/vesper/idn/bin, FFmpeg's libraries in
# ../lib, where the programs look first): idn-codec (IDN Voice's talkback and in-ear feeds, site
# media) and FFmpeg's ffmpeg and ffprobe (IDN's library, the offline desk's exports). Their
# FFmpeg is BtbN's LGPL-only build, unchanged: an exception for IDN's helpers alone (the server
# keeps Ubuntu's FFmpeg).
install -d "$pkg/usr/lib/vesper/idn/bin" "$pkg/usr/lib/vesper/idn/lib"
install -m 0755 "$helpers"/bin/* "$pkg/usr/lib/vesper/idn/bin/"
install -m 0644 "$helpers"/lib/* "$pkg/usr/lib/vesper/idn/lib/"
for p in idn-codec ffmpeg ffprobe; do
  [[ -x "$pkg/usr/lib/vesper/idn/bin/$p" ]] || { echo "IDN's helper $p is missing from the package" >&2; exit 1; }
done
install -D -m 0644 "$here/vesper.service" "$pkg/usr/lib/systemd/system/vesper.service"
install -D -m 0644 "$here/vesper-display.service" "$pkg/usr/lib/systemd/system/vesper-display.service"
install -D -m 0644 "$here/vesper-prepare-gpu.service" "$pkg/usr/lib/systemd/system/vesper-prepare-gpu.service"
install -D -m 0644 "$here/vesper.sysusers" "$pkg/usr/lib/sysusers.d/vesper.conf"
install -D -m 0644 "$here/idn-node.tmpfiles" "$pkg/usr/lib/tmpfiles.d/vesper.conf"
install -D -m 0644 "$here/vesper.default" "$pkg/etc/default/vesper"
# The server as one of the Launcher's products (docs/LAUNCHER-PLAN.md).
install -D -m 0644 "$here/launcher.d/vesper.json" "$pkg/etc/vesper/launcher.d/vesper.json"
mkdir -p "$pkg/usr/share/vesper"
cp -r "$ui" "$pkg/usr/share/vesper/ui"
cp -r "$site_manager" "$pkg/usr/share/vesper/ui/admin"
# The bundled translations: next to the UI, where vesper looks by default (--scripture-dir).
install -d "$pkg/usr/share/vesper/scripture"
install -m 0644 "$scripture"/*.vbible "$pkg/usr/share/vesper/scripture/"
[[ -f "$scripture/SOURCES.txt" ]] && install -D -m 0644 "$scripture/SOURCES.txt" "$pkg/usr/share/doc/vesper/SCRIPTURE-SOURCES.txt"
install -D -m 0644 "$root/COPYRIGHT" "$pkg/usr/share/doc/vesper/copyright"
install -m 0644 "$root/LICENSE-MIT" "$root/LICENSE-APACHE" "$pkg/usr/share/doc/vesper/"
# The ProPresenter 7 schemas compiled into the importer: their source and MIT licence.
install -m 0644 "$root/crates/pro-import/PROTO.md" "$pkg/usr/share/doc/vesper/PROPRESENTER-SCHEMAS.md"
install -m 0644 "$root/docs/PACKAGING.md" "$pkg/usr/share/doc/vesper/"
install -m 0644 "$root/packaging/RCLONE-NOTICE.txt" "$pkg/usr/share/doc/vesper/"
# FFmpeg's LGPL text and the notice naming the build IDN's helpers carry, its source and the
# offer to provide it.
install -m 0644 "$helpers/FFMPEG-LICENSE.txt" "$pkg/usr/share/doc/vesper/FFMPEG-LICENSE.txt"
install -m 0644 "$here/FFMPEG-NOTICE.txt" "$pkg/usr/share/doc/vesper/FFMPEG-NOTICE.txt"
for s in postinst prerm postrm; do install -m 0755 "$here/debian/$s" "$pkg/DEBIAN/$s"; done
printf '%s\n' /etc/default/vesper /etc/vesper/launcher.d/vesper.json > "$pkg/DEBIAN/conffiles"
deps="$(shlibs "$pkg/usr/bin/vesper")"
# IDN's helpers' libraries beyond their own FFmpeg: dpkg-shlibdeps maps their FFmpeg sonames to
# Ubuntu's packages (it doesn't follow their run path), so the packages named by the bundled
# libraries' sonames (libavcodec.so.62 → libavcodec62) are left out; so are exact libc pins
# (`<<`, `>>`) Ubuntu's symbols files give for BtbN's libavcodec (it links ld.so and libmvec
# directly; built against an old glibc, it needs only the minimum versions kept).
bundled="$(for so in "$pkg/usr/lib/vesper/idn/lib"/*; do b="$(basename "$so")"; echo "${b%%.so.*}${b##*.so.}"; done)"
while IFS= read -r d || [[ -n $d ]]; do
  d="${d# }"
  [[ $d == *"(<<"* || $d == *"(>>"* ]] && continue
  grep -qxF -- "${d%%[ (]*}" <<< "$bundled" || deps+=", $d"
done < <(shlibs "$pkg/usr/lib/vesper/idn/bin"/* "$pkg/usr/lib/vesper/idn/lib"/* | tr ',' '\n')
# Loaded at run time, so invisible to ldd: the Vulkan loader and Mesa's drivers (wgpu; Mesa's
# lavapipe is the software fallback), the VA-API drivers (hardware video decode, AMD through
# mesa-va-drivers, Intel through intel-media-va-driver), avahi (the box's <host>.local name;
# the server announces _vesper._tcp itself), fonts for slide text, and the tools the
# maintainer scripts use. The Launcher updates and monitors the server. Ubuntu's FFmpeg
# command-line tools aren't needed (IDN Beta14): media preparation probes and converts in the
# server through IDN's FFmpeg adapter, on Ubuntu's libraries (`dpkg-shlibdeps` finds them); the
# ffmpeg and ffprobe IDN's own helpers run are the package's (/usr/lib/vesper/idn/bin).
extra="libvulkan1, mesa-vulkan-drivers, mesa-va-drivers, avahi-daemon, fonts-dejavu-core, systemd, init-system-helpers, vesper-launcher (>= ${min_launcher})"
finish "$pkg" "$out/vesper_${version}-${revision}_${arch}.deb" <<EOF
Package: vesper
Version: ${version}-${revision}
Architecture: ${arch}
Maintainer: Dylan Charpentier <info@adcnetwork.org>
Depends: ${deps}, ${extra}
Recommends: intel-media-va-driver, fonts-liberation
Suggests: libreoffice-impress
Section: video
Priority: optional
Description: Vesper presentation server (headless render and playout)
 Vesper renders slides, media and stage displays on the GPU and sends every
 screen over IDN Open Protocol (compatible with NDI®). It is controlled over
 the network by Vesper Oriel or a browser (served at http://<box>:5555/).
 .
 This package runs it as the systemd service vesper.service, as the vesper
 user, with its data in /var/lib/vesper. The Vesper Launcher (its own
 package) updates it from the site's update channel.
EOF

# ---- vesper-launcher: the Launcher service and its tray --------------------------------------
pkg="$work/vesper-launcher"
mkdir -p "$pkg/DEBIAN"
install -D -m 0755 "$launcher" "$pkg/usr/bin/vesper-launcher"
strip --strip-unneeded "$pkg/usr/bin/vesper-launcher"
install -D -m 0644 "$here/vesper-launcher.service" "$pkg/usr/lib/systemd/system/vesper-launcher.service"
install -d "$pkg/etc/vesper"
"$root/packaging/launcher-channel.sh" "$here/launcher.json" "$pkg/etc/vesper/launcher.json"
chmod 0644 "$pkg/etc/vesper/launcher.json"
install -d "$pkg/etc/vesper/launcher.d"
# (No vesper-idn-node.json any more: the IDN Node package is retired. On a machine upgraded from
# a Launcher that shipped it, dpkg keeps the file as an obsolete conffile, so the Launcher there
# still knows an installed vesper-idn-node package until the migration removes it.)
install -D -m 0644 "$root/COPYRIGHT" "$pkg/usr/share/doc/vesper-launcher/copyright"
install -m 0644 "$root/LICENSE-MIT" "$root/LICENSE-APACHE" "$pkg/usr/share/doc/vesper-launcher/"
# The Launcher's window (its local API serves it at / and /tray): Oriel's web build's
# launcher.html and the files that page needs (from the build's manifest), nothing else.
launcher_ui="$pkg/usr/share/vesper-launcher/ui"
while read -r f; do
  install -D -m 0644 "$ui/$f" "$launcher_ui/$f"
done < <(node "$root/apps/oriel/scripts/page-files.mjs" "$ui" launcher.html)
[[ -f "$launcher_ui/launcher.html" ]] && compgen -G "$launcher_ui/assets/*.js" > /dev/null \
  || { echo "the Launcher's window is missing from its package" >&2; exit 1; }
# The tray icon and window (desktops; its own vesper-launcher-tray package until 0.2.0).
install -D -m 0755 "$tray" "$pkg/usr/bin/vesper-launcher-tray"
strip --strip-unneeded "$pkg/usr/bin/vesper-launcher-tray"
install -D -m 0644 "$here/vesper-launcher-tray.desktop" "$pkg/usr/share/applications/vesper-launcher-tray.desktop"
# Started at every log-in (XDG autostart, desktop sessions only): the tray's colour and the
# first-run wizard. (An icon only there: --autostart; the menu entry opens its window.)
install -d "$pkg/etc/xdg/autostart"
sed 's|^Exec=vesper-launcher-tray$|Exec=vesper-launcher-tray --autostart|' "$here/vesper-launcher-tray.desktop" \
  > "$pkg/etc/xdg/autostart/vesper-launcher-tray.desktop"
chmod 0644 "$pkg/etc/xdg/autostart/vesper-launcher-tray.desktop"
grep -q -- '--autostart' "$pkg/etc/xdg/autostart/vesper-launcher-tray.desktop"
install -D -m 0644 "$root/apps/launcher-tray/src-tauri/icons/128x128.png" "$pkg/usr/share/icons/hicolor/128x128/apps/vesper-launcher.png"
install -D -m 0644 "$root/apps/launcher-tray/src-tauri/icons/32x32.png" "$pkg/usr/share/icons/hicolor/32x32/apps/vesper-launcher.png"
# Every file of the old vesper-launcher-tray package is in this one (its doc folder too), so
# dpkg removes that package when this one replaces it ("disappeared"). No Breaks on it: apt
# could only satisfy that by removing the package, and the Launcher's apt never removes one.
install -D -m 0644 "$root/COPYRIGHT" "$pkg/usr/share/doc/vesper-launcher-tray/copyright"
install -m 0644 "$root/LICENSE-MIT" "$root/LICENSE-APACHE" "$pkg/usr/share/doc/vesper-launcher-tray/"
# Vesper Camera's program, started by the tray (the Launcher itself sets the camera's driver up
# when it is first turned on).
install -D -m 0755 "$camera/idn-display" "$pkg/usr/lib/vesper-launcher/idn-display"
for s in postinst prerm postrm; do install -m 0755 "$here/debian/vesper-launcher.$s" "$pkg/DEBIAN/$s"; done
printf '%s\n' /etc/vesper/launcher.json /etc/xdg/autostart/vesper-launcher-tray.desktop > "$pkg/DEBIAN/conffiles"
# The Launcher's libraries in Depends; the tray's GUI libraries (WebKitGTK, GTK, ...: what the
# tray and Vesper Camera's program need beyond the Launcher's) in Recommends, so a headless server or display box
# installed with --no-install-recommends gets no desktop stack (the Launcher's own updates
# never install Recommends), and the tray isn't started there (autostart is a desktop
# session's). One dpkg-shlibdeps run over all: a library more than one uses gets
# the highest minimum.
own="$(shlibs "$pkg/usr/bin/vesper-launcher" | tr ',' '\n' | sed 's/^ *//; s/[ (].*//' | sort -u)"
deps=""
recs=""
while IFS= read -r d || [[ -n $d ]]; do
  d="${d# }"
  if grep -qxF -- "${d%%[ (]*}" <<< "$own"; then deps+="${deps:+, }$d"; else recs+="${recs:+, }$d"; fi
done < <(shlibs "$pkg/usr/bin/vesper-launcher" "$pkg/usr/bin/vesper-launcher-tray" "$pkg/usr/lib/vesper-launcher/idn-display" | tr ',' '\n')
[[ -n $deps && -n $recs ]] || { echo "no Launcher or no tray libraries (Depends: $deps; Recommends: $recs)" >&2; exit 1; }
# The tray icon's library is loaded at run time (libayatana-appindicator).
finish "$pkg" "$out/vesper-launcher_${launcher_version}-${revision}_${arch}.deb" <<EOF
Package: vesper-launcher
Version: ${launcher_version}-${revision}
Architecture: ${arch}
Maintainer: Dylan Charpentier <info@adcnetwork.org>
Depends: ${deps}, systemd, init-system-helpers
Recommends: ${recs}, libayatana-appindicator3-1
Provides: vesper-launcher-tray (= ${launcher_version}-${revision})
Replaces: vesper (<< 0.1.0-2), vesper-launcher-tray
Breaks: vesper (<< 0.1.0-2)
Section: admin
Priority: optional
Description: Vesper Launcher (installs, updates and monitors Vesper)
 The Vesper Launcher runs on every Vesper machine: it installs and updates
 the Vesper products there from the site's update channel (signed packages,
 rolled back automatically when a new version doesn't come up), starts and
 monitors them, acts on the machine's role (presentation server, display box)
 and reports to the site. Its window is at http://127.0.0.1:5556/.
 .
 On a desktop, its tray icon (in the Launcher's status colour, started at
 every log-in) opens a small window with the products on this machine
 (Launch, Stop, Update, Logs), the first-run setup (role, joining the site)
 and the diagnostics page. The tray's libraries are recommended, not
 required: installed with --no-install-recommends (a headless server or
 display box), the Launcher runs without them.
 .
 Alone, this package makes a display box or a control PC; the vesper package
 adds the server.
EOF

rmdir "$work" 2>/dev/null || true
