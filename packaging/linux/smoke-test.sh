#!/usr/bin/env bash
# Smoke test of the .debs in throwaway Ubuntu containers (podman, rootless), never on the host:
#   1. apt installs the server and the Launcher (with its tray) with their dependencies,
#      without Recommends (no IDN Node package: the server hosts the machine's Node); `vesper
#      --help` runs; the vesper user, its groups (idn among them) and the data folder exist;
#      systemd accepts the units; nothing in the Launcher's or the server's `ldd` is missing; the
#      tray starts at log-in (XDG autostart, with --autostart; the menu entry without). The
#      tray's libraries are only recommended: missing here, then installed from the package's
#      Recommends, after which nothing in the tray's `ldd` is missing either.
#   1b. Upgrade from 0.2.0's two packages (stand-ins made here from the new package: the
#      Launcher without the tray, and vesper-launcher-tray with the tray, its libraries as
#      Depends and its autostart entry without --autostart): the new vesper-launcher, installed
#      the way the Launcher's self-update does (apt-get with its options, --no-remove,
#      --no-install-recommends), replaces the tray's package, which dpkg removes; the tray's
#      files belong to vesper-launcher; its autostart entry is the new one; the tray's libraries
#      stay (recommended, not auto-removable). On a machine without the tray's package the
#      same update brings no desktop libraries.
#   2. The container boots systemd, the Launcher configured with GitHub checks off (no
#      network calls of its own in the test): the service starts by itself (no GPU in the container:
#      Mesa's software renderer), answers on :5555 and serves the control UI, hosting the IDN
#      Node (`idnNode.mode` hosted, its socket in /run/idn-node); the Launcher
#      runs, serves its window (launcher.html from /usr/share/vesper-launcher/ui) and knows the
#      installed version (dpkg's); a display box (vesper-display enabled)
#      keeps its unit usable across apt remove + install, and the Launcher runs again; then
#      purge keeps /var/lib/vesper.
#      The Launcher has no IDN Node product (the vesper-idn-node package is retired), and its
#      diagnostics run IDN's network checks (its doctor library, in the Launcher's own process).
#      Without the server (purged),
#      the Launcher alone keeps running: a display box or a control PC (the Launcher-only
#      install).
#      With a previous package, it is installed first and upgraded from (an older package with
#      the Launcher inside: the upgrade moves it to its own package; or one without the
#      Launcher: the upgrade starts it). First through the Launcher, as the site's channel
#      would: the Launcher (and the server's product file, which revision 1 doesn't have) is
#      added by hand, and the server's package, signed with a throwaway key
#      (packaging/linux/smoke-sign.py, python3-cryptography), is uploaded to its local API and
#      installed by its update action; then apt installs every package, as by hand.
#
#   packaging/linux/smoke-test.sh [packaging/out/vesper_<version>_amd64.deb [previous.deb [previous-launcher.deb]]]
#
# (A previous server that depends on the Launcher needs the Launcher of its time as well.)
#
# The Launcher's package is the newest in the server package's folder.
#   packaging/linux/smoke-test.sh --mosaic-display [vesper-mosaic-display_<version>_amd64.deb]
#
# Vesper Mosaic's package (tested after the others when it is in the server package's
# folder, or alone with --mosaic-display): apt installs it with its dependencies; nothing in
# `ldd` is missing; its user is in video, render and idn; systemd accepts its unit, which isn't
# enabled by the package (the Launcher's display box role does that). Booted (systemd in the
# container, no display card: no screens, Mesa's software renderer), the service starts when
# enabled, answers its loopback API (`GET box`: product, version, API 1, no fingerprint before
# joining; `GET state`), refuses changes there (403) and calls without a token on its HTTPS port
# (401), hosts the machine's IDN Node (its socket in /run/idn-node, its state in the program's
# folder); `join` refuses a code that isn't six digits; purge removes its state.
#
# /run/idn-node is the machine's folder (tmpfiles.d, root:idn 0770): starting a Vesper service
# never re-owns it or what a separately installed Node keeps there, and a service started after
# something removed it makes it again.
#
# Every check stops the test when it fails: the container scripts run under `bash -e`, which
# ignores a failure anywhere but last in an `A && B` list, so checks are written `A || fail …`.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"

# Vesper Mosaic's package in a container of its own ($1: the .deb).
mosaic_smoke() {
  local mdeb mname image
  mdeb="$(realpath "$1")"
  image="docker.io/library/ubuntu:$(. /etc/os-release && echo "$VERSION_ID")"
  mname="vesper-mosaic-smoke-$$"
  echo "== $(basename "$mdeb") on $image"
  podman rm -f "$mname" >/dev/null 2>&1 || true
  podman run -d --name "$mname" --privileged --systemd=always -v "$mdeb:/tmp/vesper-mosaic-display.deb:ro" "$image" \
    bash -c 'apt-get update -qq && DEBIAN_FRONTEND=noninteractive apt-get install -y -qq systemd systemd-sysv >/dev/null && ln -sf /dev/null /etc/systemd/system/tmp.mount && exec /sbin/init' >/dev/null
  for _ in $(seq 120); do
    podman exec "$mname" test -d /run/systemd/system 2>/dev/null && break
    sleep 2
  done
  local rc=0
  podman exec "$mname" bash -euc '
    fail() { echo "FAILED: $*" >&2; exit 1; }
    export DEBIAN_FRONTEND=noninteractive
    rm -f /usr/sbin/policy-rc.d
    apt-get install -y -qq --no-install-recommends /tmp/vesper-mosaic-display.deb curl >/dev/null
    echo "-- vesper-mosaic-display --version: $(vesper-mosaic-display --version)"
    vesper-mosaic-display --help | grep -q "join"
    ! ldd /usr/bin/vesper-mosaic-display | grep "not found" || fail "missing libraries"
    echo "-- user"; id vesper-mosaic-display
    for g in video render idn; do id -nG vesper-mosaic-display | grep -qw "$g"; done
    echo "-- unit"; systemd-analyze verify /usr/lib/systemd/system/vesper-mosaic-display.service || fail "systemd rejects the unit"
    echo "unit OK"
    # The machine'"'"'s IDN Node folder, made by the package (tmpfiles.d), not by the unit.
    echo "-- /run/idn-node: $(stat -c "%U:%G %a" /run/idn-node)"
    test "$(stat -c "%U:%G %a" /run/idn-node)" = "root:idn 770" || fail "/run/idn-node is not root:idn 0770"
    ! grep -q "^RuntimeDirectory" /usr/lib/systemd/system/vesper-mosaic-display.service || fail "the unit declares a RuntimeDirectory"
    # What a separately installed Node keeps there (as IDN'"'"'s own service does: group idn).
    install -m 0660 -g idn /dev/null /run/idn-node/installed-node.lock
    state="$(systemctl is-enabled vesper-mosaic-display.service 2>/dev/null || true)"
    echo "-- enabled by the package: $state"; test "$state" != enabled
    if vesper-mosaic-display --state /tmp/nobox join 12345 2>/tmp/join.err; then
      echo "a five-digit code was taken"; exit 1
    fi
    grep -q "six digits" /tmp/join.err || fail "join: $(cat /tmp/join.err)"
    echo "-- join refuses a bad code: $(cat /tmp/join.err)"
    grep -q "http://127.0.0.1:5558/api/v1/box" /etc/vesper/launcher.d/vesper-mosaic-display.json || fail "no health URL in the product file"
    echo "-- the product file for the Launcher"
    # The join as the Launcher runs it (a client of the Node in the service only): no service
    # yet, so a clear error.
    if vesper-mosaic-display --idn-node client-only join 123456 --wait 1 2>/tmp/join2.err; then
      echo "a join went through without an IDN Node"; exit 1
    fi
    grep -q "no IDN Node to join with" /tmp/join2.err || fail "client-only join: $(cat /tmp/join2.err)"
    echo "-- client-only join without a Node: $(cat /tmp/join2.err)"
    # The machine ID as the display box role of the Launcher hands it over (a drop-in).
    mkdir -p /etc/systemd/system/vesper-mosaic-display.service.d
    printf "[Service]\nEnvironment=VESPER_MACHINE_ID=smoke-machine-1\n" > /etc/systemd/system/vesper-mosaic-display.service.d/vesper-launcher.conf
    systemctl daemon-reload
    systemctl enable --quiet --now vesper-mosaic-display.service
    for i in $(seq 60); do curl -fsS -o /dev/null http://127.0.0.1:5558/api/v1/box 2>/dev/null && break; sleep 1; done
    echo "-- service: $(systemctl is-active vesper-mosaic-display.service)"
    systemctl is-active --quiet vesper-mosaic-display.service
    # The device cgroup lets the service open the HDMI-CEC adapters (display power).
    devices="$(systemctl show -p DeviceAllow --value vesper-mosaic-display.service)"; echo "-- devices: $devices"
    echo "$devices" | grep -q "char-cec rw" || fail "the unit does not allow the HDMI-CEC devices"
    info="$(curl -fsS http://127.0.0.1:5558/api/v1/box)"; echo "-- box: $info"
    echo "$info" | grep -q "\"product\":\"vesper-mosaic-display\""
    echo "$info" | grep -q "\"api\":1"
    echo "$info" | grep -q "\"machine\":\"smoke-machine-1\""
    ! echo "$info" | grep -q "\"fingerprint\"" || fail "a fingerprint before joining"
    echo "-- state: $(curl -fsS http://127.0.0.1:5558/api/v1/state)"
    code="$(curl -s -o /dev/null -w "%{http_code}" -X POST -H "content-type: application/json" -d "{\"screen\":1,\"source\":\"X (Y)\"}" http://127.0.0.1:5558/api/v1/feed)"
    echo "-- loopback feed: $code"; test "$code" = 403
    # The join code goes to the service on loopback: root and the service user only (the
    # secret the service writes at its start, 0600), six digits.
    secret_file=/var/lib/vesper-mosaic-display/loopback-secret
    test "$(stat -c "%U %a" "$secret_file")" = "vesper-mosaic-display 600" || fail "the loopback secret is $(stat -c "%U:%G %a" "$secret_file")"
    sec="x-vesper-box-secret: $(cat "$secret_file")"
    echo "-- join state: $(curl -fsS -H "$sec" http://127.0.0.1:5558/api/v1/join)"
    curl -fsS -H "$sec" http://127.0.0.1:5558/api/v1/join | grep -q "\"state\""
    code="$(curl -s -o /dev/null -w "%{http_code}" -X POST -H "content-type: application/json" -d "{\"code\":\"123456\"}" http://127.0.0.1:5558/api/v1/join)"
    echo "-- loopback join without the secret: $code"; test "$code" = 403
    code="$(curl -s -o /dev/null -w "%{http_code}" -X POST -H "$sec" -H "Host: box.example" -H "content-type: application/json" -d "{\"code\":\"123456\"}" http://127.0.0.1:5558/api/v1/join)"
    echo "-- loopback join named for another host: $code"; test "$code" = 403
    code="$(curl -s -o /dev/null -w "%{http_code}" -X POST -H "$sec" -H "content-type: application/json" -d "{\"code\":\"12345\"}" http://127.0.0.1:5558/api/v1/join)"
    echo "-- loopback join with a bad code: $code"; test "$code" = 400
    # Another local user cannot read the secret, so the service refuses its code.
    if setpriv --reuid nobody --regid nogroup --clear-groups vesper-mosaic-display join 123456 --wait 1 2>/tmp/join4.err; then
      echo "another user joined the box"; exit 1
    fi
    grep -q "root or the box service" /tmp/join4.err || fail "another user: $(cat /tmp/join4.err)"
    echo "-- another user: $(cat /tmp/join4.err)"
    if vesper-mosaic-display join 12345 2>/tmp/join3.err; then echo "a bad code was taken"; exit 1; fi
    # The HTTPS port opens after the loopback one (its certificate is made in between): asked
    # until it answers.
    for i in $(seq 60); do code="$(curl -sk -o /dev/null -w "%{http_code}" https://127.0.0.1:5557/api/v1/box)" && break; sleep 1; done
    echo "-- HTTPS without a token: $code (try $i)"; test "$code" = 401 || {
      journalctl -u vesper-mosaic-display --no-pager -o short-precise | tail -n 40; fail "the HTTPS port answers $code"; }
    echo "-- ports: $(journalctl -u vesper-mosaic-display --no-pager -o cat | grep -oE "^[^ ]+ +INFO.*(loopback API|box API|self-signed)" | tr "\n" ";")"
    test -S /run/idn-node/node.sock || fail "no hosted Node socket"
    test -d /var/lib/vesper-mosaic-display/idn-node || fail "no hosted Node state folder"
    echo "-- the IDN Node is hosted in the program: $(stat -c "%U:%G %a %n" /run/idn-node/node.sock)"
    # Starting the service left the machine'"'"'s folder and the installed Node'"'"'s file alone, and
    # the service user (group idn) made its socket in it; the same after a restart.
    for round in start restart; do
      [ "$round" = start ] || { systemctl restart vesper-mosaic-display.service
        for i in $(seq 60); do test -S /run/idn-node/node.sock && break; sleep 1; done; }
      test "$(stat -c "%U:%G %a" /run/idn-node)" = "root:idn 770" || fail "after $round: /run/idn-node is $(stat -c "%U:%G %a" /run/idn-node)"
      test "$(stat -c "%U:%G %a" /run/idn-node/installed-node.lock)" = "root:idn 660" || fail "after $round: the installed Node'"'"'s file is $(stat -c "%U:%G %a" /run/idn-node/installed-node.lock)"
      test "$(stat -c "%U" /run/idn-node/node.sock)" = vesper-mosaic-display || fail "after $round: the socket is $(stat -c "%U:%G" /run/idn-node/node.sock)"
    done
    echo "-- /run/idn-node not re-owned by start or restart"
    # Removed since boot (an installed Node'"'"'s unit may remove it at its stop): made again.
    systemctl stop vesper-mosaic-display.service
    rm -rf /run/idn-node
    systemctl start vesper-mosaic-display.service
    for i in $(seq 60); do test -S /run/idn-node/node.sock && break; sleep 1; done
    test -S /run/idn-node/node.sock || fail "no hosted Node socket after /run/idn-node was removed"
    test "$(stat -c "%U:%G %a" /run/idn-node)" = "root:idn 770" || fail "/run/idn-node made again as $(stat -c "%U:%G %a" /run/idn-node)"
    echo "-- /run/idn-node removed: made again at start, the Node hosted"
    # The socket comes before the loopback port (the renderer and fonts load in between, and
    # the port takes the secret written at this start): asked until it answers.
    for i in $(seq 60); do curl -fsS -H "x-vesper-box-secret: $(cat "$secret_file")" http://127.0.0.1:5558/api/v1/join >/dev/null 2>&1 && break; sleep 1; done
    curl -fsS -H "x-vesper-box-secret: $(cat "$secret_file")" http://127.0.0.1:5558/api/v1/join >/dev/null || fail "the service does not host the Node after the restart"
    # leave as root with the service stopped hosts the Node as the service user: nothing in
    # the state folder becomes root'"'"'s, and the service hosts the Node again afterwards.
    systemctl stop vesper-mosaic-display.service
    vesper-mosaic-display leave || fail "leave as root"
    test -z "$(find /var/lib/vesper-mosaic-display -user root)" || fail "root-owned files after leave: $(find /var/lib/vesper-mosaic-display -user root)"
    echo "-- leave as root left no root-owned files"
    systemctl start vesper-mosaic-display.service
    for i in $(seq 60); do test -S /run/idn-node/node.sock && break; sleep 1; done
    # The socket comes before the loopback port (the renderer and fonts load in between, and
    # the port takes the secret written at this start): asked until it answers.
    for i in $(seq 60); do curl -fsS -H "x-vesper-box-secret: $(cat "$secret_file")" http://127.0.0.1:5558/api/v1/join >/dev/null 2>&1 && break; sleep 1; done
    curl -fsS -H "x-vesper-box-secret: $(cat "$secret_file")" http://127.0.0.1:5558/api/v1/join >/dev/null || fail "the service does not host the Node after leave"
    echo "-- log"; journalctl -u vesper-mosaic-display --no-pager -o cat | cut -c1-160 | head -n 20
    systemd-analyze security vesper-mosaic-display.service --no-pager | tail -n 1
    apt-get purge -y -qq vesper-mosaic-display >/dev/null
    test ! -d /var/lib/vesper-mosaic-display || fail "purge kept /var/lib/vesper-mosaic-display"
    echo "-- purged: its state is gone"
  ' || rc=$?
  podman rm -f "$mname" >/dev/null 2>&1 || true
  return "$rc"
}

if [[ ${1:-} == --mosaic-display ]]; then
  mosaic_smoke "${2:-$(ls -t "$root"/packaging/out/vesper-mosaic-display_*_amd64.deb | head -n1)}"
  echo "== smoke test passed"
  exit 0
fi
deb="${1:-$(ls -t "$root"/packaging/out/vesper_*_amd64.deb | head -n1)}"
deb="$(realpath "$deb")"
dir="$(dirname "$deb")"
newest() { ls -t "$dir"/"$1"_*_amd64.deb 2>/dev/null | head -n1; }
launcher_deb="$(newest vesper-launcher)"
[[ -f "$launcher_deb" ]] || { echo "missing the Launcher's package next to $deb" >&2; exit 1; }
debs=(-v "$deb:/tmp/vesper.deb:ro" -v "$launcher_deb:/tmp/vesper-launcher.deb:ro")
previous="${2:-}"
prev_mount=()
if [[ -n "$previous" ]]; then
  previous="$(realpath "$previous")"
  sign_dir="$(mktemp -d)"
  trap 'rm -rf -- "$sign_dir"' EXIT
  python3 -I "$root/packaging/linux/smoke-sign.py" "$sign_dir" "$deb" vesper \
    "$(dpkg-deb -f "$deb" Version)" "linux-$(uname -m)"
  mv "$sign_dir/$(basename "$deb").minisig" "$sign_dir/vesper.minisig"
  prev_mount=(-v "$previous:/tmp/previous.deb:ro" -v "$sign_dir:/tmp/sign:ro")
  [[ -z "${3:-}" ]] || prev_mount+=(-v "$(realpath "$3"):/tmp/previous-launcher.deb:ro")
fi
release="$(. /etc/os-release && echo "$VERSION_ID")"
image="docker.io/library/ubuntu:$release"
name="vesper-smoke-$$"

echo "== $deb (+ $(basename "$launcher_deb")) on $image"
podman run --rm "${debs[@]}" "$image" bash -euc '
  fail() { echo "FAILED: $*" >&2; exit 1; }
  export DEBIAN_FRONTEND=noninteractive
  apt-get update -qq
  apt-get install -y -qq --no-install-recommends /tmp/vesper.deb /tmp/vesper-launcher.deb curl >/dev/null
  echo "-- vesper --help"; vesper --help | head -n 5
  echo "-- vesper-launcher join --help"; vesper-launcher join --help | head -n 3
  echo "-- launcher unit"; systemd-analyze verify /usr/lib/systemd/system/vesper-launcher.service || fail "systemd rejects the Launcher unit"
  echo "launcher unit OK"
  echo "-- products"; cat /etc/vesper/launcher.json /etc/vesper/launcher.d/*.json | grep -o "\"product\": \"[^\"]*\""
  # No IDN Node package (retired in 0.2.0): nothing of it is installed.
  test ! -e /etc/vesper/launcher.d/vesper-idn-node.json
  test ! -e /usr/lib/vesper-idn-node
  if dpkg-query -W vesper-idn-node >/dev/null 2>&1; then echo "vesper-idn-node got installed"; exit 1; fi
  echo "no IDN Node package"
  echo "-- tray autostart"
  grep -qx "Exec=vesper-launcher-tray --autostart" /etc/xdg/autostart/vesper-launcher-tray.desktop || fail "no tray autostart with --autostart"
  grep -qx "Exec=vesper-launcher-tray" /usr/share/applications/vesper-launcher-tray.desktop || fail "the menu entry is not the plain tray"
  test "$(dpkg -S /usr/bin/vesper-launcher-tray)" = "vesper-launcher: /usr/bin/vesper-launcher-tray" || fail "the tray is not in vesper-launcher"
  grep -qx /etc/xdg/autostart/vesper-launcher-tray.desktop /var/lib/dpkg/info/vesper-launcher.conffiles || fail "the autostart entry is no conffile"
  echo "tray starts at log-in (in the vesper-launcher package)"
  ! ldd /usr/bin/vesper-launcher | grep "not found" || fail "the Launcher misses libraries"
  # Without Recommends (a headless machine): no desktop stack, the Launcher is complete.
  ldd /usr/bin/vesper-launcher-tray | grep -q "not found" || fail "the tray'"'"'s libraries came without Recommends"
  echo "-- Recommends: $(dpkg-deb -f /tmp/vesper-launcher.deb Recommends)"
  ! dpkg-deb -f /tmp/vesper-launcher.deb Depends | grep -q "webkit\|gtk" || fail "desktop libraries in Depends"
  dpkg-deb -f /tmp/vesper-launcher.deb Recommends | grep -q "libwebkit2gtk-4.1" || fail "no WebKitGTK in Recommends"
  recs="$(dpkg-deb -f /tmp/vesper-launcher.deb Recommends | tr "," "\n" | sed "s/^ *//; s/[ (|].*//")"
  apt-get install -y -qq --no-install-recommends $recs >/dev/null
  ! ldd /usr/bin/vesper-launcher-tray | grep "not found" || fail "the tray misses libraries with the Recommends installed"
  echo "the tray'"'"'s libraries: all in Recommends"
  echo "-- user";  id vesper
  id -nG vesper | grep -qw idn
  echo "-- data";  stat -c "%U:%G %a %n" /var/lib/vesper
  echo "-- unit";  systemd-analyze verify /usr/lib/systemd/system/vesper.service || fail "systemd rejects vesper.service"
  echo "unit OK"
  echo "-- display unit"; systemd-analyze verify /usr/lib/systemd/system/vesper-display.service || fail "systemd rejects vesper-display.service"
  echo "display unit OK"
  systemd-analyze verify /usr/lib/systemd/system/vesper-prepare-gpu.service || fail "systemd rejects vesper-prepare-gpu.service"
  ! grep -q "^RuntimeDirectory=.*idn-node" /usr/lib/systemd/system/vesper.service /usr/lib/systemd/system/vesper-display.service || fail "a server unit declares /run/idn-node its own"
  echo "-- /run/idn-node: $(stat -c "%U:%G %a" /run/idn-node)"
  test "$(stat -c "%U:%G %a" /run/idn-node)" = "root:idn 770" || fail "/run/idn-node is not root:idn 0770"
  echo "-- enabled"; ls /etc/systemd/system/multi-user.target.wants/ | grep vesper
  echo "-- libraries"; ldd /usr/bin/vesper | grep -c "=> /"
  ! ldd /usr/bin/vesper | grep "not found" || fail "missing libraries"
  # The IDN helpers are vesper itself (vesper --idn-helper NAME): the plugin host starts and
  # ends with its input; no idn-plugin-host program is left from an earlier package.
  ! test -e /usr/bin/idn-plugin-host || fail "an old /usr/bin/idn-plugin-host is still installed"
  /usr/bin/vesper --idn-helper idn-plugin-host < /dev/null || fail "vesper --idn-helper idn-plugin-host failed"
  rc=0; /usr/bin/vesper --idn-helper no-such-helper 2> /dev/null || rc=$?
  [[ $rc == 2 ]] || fail "vesper --idn-helper no-such-helper exited $rc, not 2"
  # The IDN helper programs in their folder, each with its libraries, FFmpeg from the lib/ of
  # the package (never of the system), and the FFmpeg notices.
  for p in idn-codec ffmpeg ffprobe; do
    test -x /usr/lib/vesper/idn/bin/$p || fail "no $p in /usr/lib/vesper/idn/bin"
    ! ldd /usr/lib/vesper/idn/bin/$p | grep "not found" || fail "$p misses libraries"
    ! ldd /usr/lib/vesper/idn/bin/$p | grep -E "libav|libsw" | sed "s#/idn/bin/[.][.]/lib/#/idn/lib/#" | grep -v "=> /usr/lib/vesper/idn/lib/" || fail "$p takes FFmpeg from outside /usr/lib/vesper/idn/lib"
  done
  /usr/lib/vesper/idn/bin/ffprobe -hide_banner -version | head -n 1
  # (By the package: the image leaves /usr/share/doc out when it installs.)
  for f in FFMPEG-LICENSE.txt FFMPEG-NOTICE.txt; do
    dpkg -L vesper | grep -x "/usr/share/doc/vesper/$f" > /dev/null || fail "no $f in the package"
  done
  echo "IDN helpers OK"
'

echo "== upgrade from 0.2.0's vesper-launcher + vesper-launcher-tray"
podman run --rm -v "$launcher_deb:/tmp/vesper-launcher.deb:ro" "$image" bash -euc '
  fail() { echo "FAILED: $*" >&2; exit 1; }
  export DEBIAN_FRONTEND=noninteractive
  # A full install, as on a desktop: the image leaves out /usr/share/doc (dpkg path-exclude),
  # and dpkg only drops the old package when every file of it is taken over (on a minimized
  # system the old package stays listed, holding only its left-out doc files).
  rm -f /etc/dpkg/dpkg.cfg.d/excludes
  apt-get update -qq
  # The stand-ins, made from the new package: 0.2.0'"'"'s files and control fields, an older version.
  old=0.1.1-2
  new="$(dpkg-deb -f /tmp/vesper-launcher.deb Version)"
  s=/tmp/standin; mkdir -p $s/new; dpkg-deb -R /tmp/vesper-launcher.deb $s/new
  tray_files="usr/bin/vesper-launcher-tray usr/share/applications usr/share/icons usr/share/doc/vesper-launcher-tray etc/xdg"
  cp -a $s/new $s/launcher; mkdir -p $s/tray/DEBIAN
  for f in $tray_files; do mkdir -p "$s/tray/$(dirname $f)"; mv "$s/launcher/$f" "$s/tray/$f"; done
  rmdir $s/launcher/etc/xdg 2>/dev/null || true
  sed -i "s/ --autostart\$//" $s/tray/etc/xdg/autostart/vesper-launcher-tray.desktop
  printf "%s\n" /etc/vesper/launcher.json > $s/launcher/DEBIAN/conffiles
  printf "%s\n" /etc/xdg/autostart/vesper-launcher-tray.desktop > $s/tray/DEBIAN/conffiles
  rm -f $s/launcher/DEBIAN/md5sums
  sed -i -e "s/^Version: .*/Version: $old/" -e "/^Recommends:/d" -e "/^Provides:/d" \
    -e "s/^Replaces: .*/Replaces: vesper (<< 0.1.0-2)/" $s/launcher/DEBIAN/control
  recs="$(dpkg-deb -f /tmp/vesper-launcher.deb Recommends)"
  printf "Package: vesper-launcher-tray\nVersion: %s\nArchitecture: %s\nMaintainer: Smoke Test <smoke@example.org>\nDepends: %s, vesper-launcher\nDescription: stand-in\n" \
    "$old" "$(dpkg --print-architecture)" "$recs" > $s/tray/DEBIAN/control
  dpkg-deb --root-owner-group -b $s/launcher /tmp/old-launcher.deb >/dev/null
  dpkg-deb --root-owner-group -b $s/tray /tmp/old-tray.deb >/dev/null
  # The Launcher'"'"'s self-update: its apt options (crates/vesper-launcher/src/install.rs).
  launcher_apt() {
    apt-get install -y -q --allow-downgrades --no-remove -o Dpkg::Options::=--force-confdef \
      -o Dpkg::Options::=--force-confold --no-install-recommends "$@"
  }
  # A headless machine (0.2.0'"'"'s Launcher alone): the update brings no desktop libraries.
  apt-get install -y -qq --no-install-recommends /tmp/old-launcher.deb >/dev/null
  launcher_apt /tmp/vesper-launcher.deb >/tmp/headless.log 2>&1 || { cat /tmp/headless.log; fail "the headless update"; }
  test "$(dpkg-query -W -f="\${Version}" vesper-launcher)" = "$new" || fail "headless: not updated"
  if dpkg-query -W -f="\${Package} \${db:Status-Status}\n" "libwebkit2gtk*" 2>/dev/null | grep -q " installed"; then fail "headless: WebKitGTK installed"; fi
  echo "-- headless $old -> $new: no desktop libraries"
  apt-get purge -y -qq vesper-launcher >/dev/null
  # A desktop: 0.2.0'"'"'s Launcher and tray.
  apt-get install -y -qq --no-install-recommends /tmp/old-launcher.deb /tmp/old-tray.deb >/dev/null
  echo "-- before: $(dpkg-query -W -f="\${Package} \${Version}; " vesper-launcher vesper-launcher-tray)"
  launcher_apt /tmp/vesper-launcher.deb >/tmp/upgrade.log 2>&1 || { cat /tmp/upgrade.log; fail "the update over the tray'"'"'s package"; }
  grep -i "disappear" /tmp/upgrade.log | head -n 2
  test "$(dpkg-query -W -f="\${Version}" vesper-launcher)" = "$new" || fail "not updated"
  st="$(dpkg-query -W -f="\${db:Status-Status}" vesper-launcher-tray 2>/dev/null || true)"
  test "$st" != installed || fail "vesper-launcher-tray is still installed"
  for f in /usr/bin/vesper-launcher-tray /etc/xdg/autostart/vesper-launcher-tray.desktop /usr/share/applications/vesper-launcher-tray.desktop /usr/share/icons/hicolor/128x128/apps/vesper-launcher.png; do
    test "$(dpkg -S "$f" | cut -d: -f1)" = vesper-launcher || fail "$f: $(dpkg -S "$f")"
  done
  grep -qx "Exec=vesper-launcher-tray --autostart" /etc/xdg/autostart/vesper-launcher-tray.desktop || fail "the autostart entry was not updated"
  test -z "$(dpkg --audit)" || fail "dpkg --audit: $(dpkg --audit)"
  apt-get check -qq || fail "apt-get check"
  ! ldd /usr/bin/vesper-launcher-tray | grep "not found" || fail "the tray misses libraries after the update"
  apt-get -s autoremove | grep -i "^Remv libwebkit2gtk" && fail "the tray'"'"'s libraries are auto-removable"
  echo "-- desktop $old (+ tray $old) -> $new: tray package replaced, its files and libraries kept, autostart --autostart"
'

echo "== boot test (systemd in the container)"
cleanup() {
  podman rm -f "$name" >/dev/null 2>&1 || true
  [[ -z "${sign_dir:-}" ]] || rm -rf -- "$sign_dir"
}
trap cleanup EXIT
# --privileged stays inside rootless podman's user namespace; systemd needs it to set up the
# unit's sandbox (namespaces, capabilities).
# tmp.mount masked: Ubuntu's systemd (259 on 26.04) mounts a fresh tmpfs on /tmp at boot,
# hiding the packages mounted there.
# --pids-limit=-1: with podman's 2048, systemd gives a service 15 % of that (307 tasks), far below
# a real machine's thousands: the server's programs together need more on a machine of 16 cores.
podman run -d --name "$name" --pids-limit=-1 --privileged --systemd=always "${debs[@]}" "${prev_mount[@]}" "$image" \
  bash -c 'apt-get update -qq && DEBIAN_FRONTEND=noninteractive apt-get install -y -qq systemd systemd-sysv >/dev/null && ln -sf /dev/null /etc/systemd/system/tmp.mount && exec /sbin/init' >/dev/null
for _ in $(seq 120); do
  podman exec "$name" test -d /run/systemd/system 2>/dev/null && break
  sleep 2
done
podman exec "$name" bash -euc '
  fail() { echo "FAILED: $*" >&2; exit 1; }
  export DEBIAN_FRONTEND=noninteractive
  # The image forbids starting services from maintainer scripts; a real machine does not.
  rm -f /usr/sbin/policy-rc.d
  # The Launcher without GitHub checks (no network calls of its own here): its configuration
  # file in place before the package, kept by every install below (confold).
  mkdir -p /etc/vesper
  # (A beta release: the file already has a "github" object, its channel: the switch goes into it,
  # as a second "github" key would make the file invalid.)
  dpkg-deb --fsys-tarfile /tmp/vesper-launcher.deb | tar -xO ./etc/vesper/launcher.json > /tmp/launcher.json
  if grep -q "\"github\": {" /tmp/launcher.json; then
    sed "s/\"github\": {/\"github\": {\"enabled\": false, /" /tmp/launcher.json > /etc/vesper/launcher.json
  else
    sed "1a\\  \"github\": {\"enabled\": false}," /tmp/launcher.json > /etc/vesper/launcher.json
  fi
  grep -q "\"github\": {\"enabled\": false" /etc/vesper/launcher.json
  [ "$(grep -c "\"github\"" /etc/vesper/launcher.json)" = 1 ] || fail "two github keys in launcher.json"
  echo "-- Launcher: GitHub checks off"
  launcher_up() {
    for i in $(seq 30); do curl -fsS -o /dev/null http://127.0.0.1:5556/launcher/v1/status 2>/dev/null && return 0; sleep 1; done
    return 1
  }
  if [ -f /tmp/previous.deb ]; then
    apt-get install -y -qq --no-install-recommends -o Dpkg::Options::=--force-confold $(ls /tmp/previous.deb /tmp/previous-launcher.deb 2>/dev/null) curl >/dev/null
    echo "-- previous: $(dpkg-query -W -f="\${Version}" vesper), launcher $(dpkg-query -W -f="\${Version}" vesper-launcher 2>/dev/null || echo none), service $(systemctl is-active vesper.service || true)"
    # Through the Launcher, like an update from the site channel: from its local API.
    new="$(dpkg-deb -f /tmp/vesper.deb Version)"
    apt-get install -y -qq --no-install-recommends -o Dpkg::Options::=--force-confold /tmp/vesper-launcher.deb >/dev/null
    install -D -m 0644 /tmp/sign/smoke.pub /etc/vesper/update-keys/smoke.pub
    # (The server as a product of the Launcher: the file the new package brings.)
    if [ ! -f /etc/vesper/launcher.d/vesper.json ]; then
      dpkg-deb --fsys-tarfile /tmp/vesper.deb | tar -xO ./etc/vesper/launcher.d/vesper.json > /etc/vesper/launcher.d/vesper.json
    fi
    systemctl restart vesper-launcher.service
    launcher_up
    curl -fsS -X POST -H "X-Vesper-Signature: $(base64 -w0 /tmp/sign/vesper.minisig)" \
      --data-binary @/tmp/vesper.deb "http://127.0.0.1:5556/launcher/v1/packages?file=vesper_${new}_amd64.deb" >/dev/null
    outcome="$(curl -sS --max-time 300 -X POST -H "Content-Type: application/json" \
      -d "{\"type\":\"update\",\"product\":\"vesper\",\"version\":\"$new\"}" http://127.0.0.1:5556/launcher/v1/actions)"
    echo "-- updated by the Launcher: $(echo "$outcome" | grep -o "\"result\":\"[a-zA-Z]*\""), vesper $(dpkg-query -W -f="\${Version} \${db:Status-Status}" vesper), service $(systemctl is-active vesper.service || true)"
    echo "$outcome" | grep -q "\"result\":\"installed\"" || { echo "$outcome"; exit 1; }
    test "$(dpkg-query -W -f="\${Version} \${db:Status-Status}" vesper)" = "$new installed"
    apt-get install -y -qq --no-install-recommends -o Dpkg::Options::=--force-confold /tmp/vesper.deb /tmp/vesper-launcher.deb >/dev/null
    echo "-- upgraded to $(dpkg-query -W -f="\${Version}" vesper), launcher $(dpkg-query -W -f="\${Version}" vesper-launcher)"
  fi
  # (From here on the log is this version'"'"'s: a previous one wrote its pairing codes there.)
  new_since="@$(date +%s)"
  apt-get install -y -qq --no-install-recommends -o Dpkg::Options::=--force-confold /tmp/vesper.deb /tmp/vesper-launcher.deb curl >/dev/null
  launcher_up
  echo "-- launcher: $(systemctl is-active vesper-launcher.service)"; systemctl is-active --quiet vesper-launcher.service
  # (Adopted from dpkg at its next health check once dpkg has finished configuring.)
  installed="$(dpkg-query -W -f="\${Version}" vesper)"
  for i in $(seq 30); do
    status="$(curl -fsS http://127.0.0.1:5556/launcher/v1/status)"
    echo "$status" | grep -q "\"version\":\"$installed\"" && break
    sleep 1
  done
  echo "-- launcher knows the installed version: $(echo "$status" | grep -o "\"version\":\"[^\"]*\"")"
  echo "$status" | grep -q "\"version\":\"$installed\""
  echo "-- the Launcher knows itself: $(echo "$status" | grep -o "\"product\":\"vesper-launcher\"[^}]*\"version\":\"[^\"]*\"" | grep -o "\"version\":\"[^\"]*\"")"
  echo "$status" | grep -q "\"product\":\"vesper-launcher\""
  # The IDN Node package is retired: the Launcher has no product for it.
  if echo "$status" | grep -q "\"product\":\"vesper-idn-node\""; then echo "the Launcher lists an IDN Node product"; exit 1; fi
  echo "-- the Launcher has no IDN Node product"
  # Its window: the package'"'"'s launcher.html (not the "isn'"'"'t installed" page) and its script.
  page="$(curl -fsS http://127.0.0.1:5556/)"
  echo "$page" | grep -q "assets/launcher-" || fail "the Launcher serves no window: $(echo "$page" | head -c 300)"
  js="$(echo "$page" | grep -o "assets/launcher-[^\"]*\.js" | head -n1)"
  curl -fsS -o /dev/null "http://127.0.0.1:5556/$js" || fail "the Launcher window'"'"'s script $js isn'"'"'t served"
  echo "-- the Launcher'"'"'s window: $(echo "$page" | grep -o "<title>[^<]*</title>"), $js"
  diag="$(curl -fsS --max-time 90 http://127.0.0.1:5556/launcher/v1/diagnostics)"
  echo "-- diagnostics: IDN checks ran: $(echo "$diag" | grep -o "\"ran\":[a-z]*"); $(echo "$diag" | grep -o "\"headline\":\"[^\"]*\"")"
  echo "$diag" | grep -q "\"ran\":true"
  for i in $(seq 60); do curl -fsS -o /dev/null http://127.0.0.1:5555/ 2>/dev/null && break; sleep 1; done
  echo "-- service: $(systemctl is-active vesper.service)"; systemctl is-active --quiet vesper.service
  # The installation had the shaders made (no GPU here: nothing to make, and no failure).
  gpu="$(journalctl -u vesper-prepare-gpu.service -o cat | grep "^GPU: " | tail -n1 || true)"
  echo "-- before the start: $gpu"; [ -n "$gpu" ] || fail "vesper-prepare-gpu.service did not run"
  ! systemctl --quiet is-failed vesper-prepare-gpu.service || fail "vesper-prepare-gpu.service failed"
  # (Before the server of the same installation was started.)
  made="$(journalctl -u vesper-prepare-gpu.service -o short-unix | grep "GPU: " | tail -n1 | cut -d. -f1)"
  began="$(journalctl -u vesper.service -o short-unix | grep "starting its programs" | tail -n1 | cut -d. -f1)"
  [ "$made" -le "$began" ] || fail "the shaders were made at $made, after the server started at $began"
  echo "-- UI";  curl -fsS http://127.0.0.1:5555/ | grep -o "<title>[^<]*</title>"
  echo "-- API"; curl -fsS http://127.0.0.1:5555/api/v1/server; echo
  # The IDN Node of the machine runs inside the server (no separate Node program in this container
  # is running): at the endpoint of the machine, its state in the data folder.
  site="$(curl -fsS http://127.0.0.1:5555/api/v1/site)"
  echo "-- IDN Node: $(echo "$site" | grep -o "\"idnNode\":{[^}]*}")"
  echo "$site" | grep -q "\"idnNode\":{\"mode\":\"hosted\""
  test -S /run/idn-node/node.sock || fail "no hosted Node socket"
  test -d /var/lib/vesper/idn-node || fail "no hosted Node state folder"
  echo "-- hosted Node socket: $(stat -c "%U:%G %a %n" /run/idn-node/node.sock)"
  # The Launcher in the site of the server on its own PC: the apps reach that server through its
  # proxy, as a paired PC (a call without a key is refused there), also after a restart.
  for i in $(seq 60); do
    code="$(curl -s http://127.0.0.1:5555/api/v1/site/pairing-code | grep -o "\"code\":\"[^\"]*\"" | cut -d"\"" -f4 || true)"
    [ -n "$code" ] && curl -s -m 60 -X POST -H "Content-Type: application/json" -d "{\"server\":\"http://127.0.0.1:5555\",\"code\":\"$code\"}" \
      http://127.0.0.1:5556/launcher/v1/setup/join | grep -q "\"join\":{\"state\":\"joined\"" && break
    sleep 1
  done
  own_link() {
    local l p i
    for i in $(seq 60); do
      l="$(curl -s -m 10 http://127.0.0.1:5556/launcher/v1/link || true)"
      echo "$l" | grep -q "\"connected\":true" && break
      sleep 1
    done
    echo "$l" | grep -q "\"connected\":true" || fail "$1: the Launcher does not reach the server on its own PC: $l"
    p="$(echo "$l" | grep -o "\"proxy\":\"[^\"]*\"" | cut -d"\"" -f4)"
    [ "$(curl -s -m 20 -o /dev/null -w "%{http_code}" "$p/api/v1/server")" = 200 ] || fail "$1: no answer through $p"
    [ "$(curl -s -m 20 -o /dev/null -w "%{http_code}" "$p/api/v1/state")" = 401 ] || fail "$1: a call without a key is not refused through $p"
    echo "-- $1: the Launcher reaches the server on its own PC (try $i)"
  }
  own_link "joined"
  systemctl restart vesper.service
  own_link "server restarted"
  for i in $(seq 60); do curl -fsS http://127.0.0.1:5555/api/v1/site 2>/dev/null | grep -q "\"idnNode\":{\"mode\":\"hosted\"" && break; sleep 1; done
  # The node program killed: the service, the API and the control program go on, and it is back.
  pid_of() { curl -fsS http://127.0.0.1:5555/api/v1/server/programs | grep -o "\"role\":\"$1\",\"state\":\"running\",\"since\":\"[^\"]*\",\"pid\":[0-9]*" | grep -o "[0-9]*$" || true; }
  hosted() { curl -fsS http://127.0.0.1:5555/api/v1/site | grep -q "\"idnNode\":{\"mode\":\"hosted\""; }
  # (Each says "starting" for a moment after the server answers.)
  node=""; control=""
  for i in $(seq 60); do node="$(pid_of node)"; control="$(pid_of control)"; [ -n "$node" ] && [ -n "$control" ] && break; sleep 1; done
  echo "-- programs: node $node, control $control"
  [ -n "$node" ] && [ -n "$control" ] || fail "the node and control programs are not both running: $(curl -fsS http://127.0.0.1:5555/api/v1/server/programs)"
  kill -KILL "$node"
  new=""; for i in $(seq 30); do new="$(pid_of node)"; [ -n "$new" ] && [ "$new" != "$node" ] && hosted && break; sleep 1; done
  [ -n "$new" ] && [ "$new" != "$node" ] && hosted || fail "the node program is not back"
  test "$(pid_of control)" = "$control" || fail "the control program did not go on"
  # A new server starts with Cantor off: no desk program until it is turned on.
  [ -z "$(pid_of desk)" ] || fail "a desk program runs while Cantor is off"
  vesper services enable cantor || fail "Cantor could not be turned on"
  # The desk program killed: the others go on, and it is back.
  desk=""; for i in $(seq 30); do desk="$(pid_of desk)"; [ -n "$desk" ] && break; sleep 1; done
  [ -n "$desk" ] || fail "no desk program once Cantor is on"
  echo "-- Cantor turned on: desk $desk"
  kill -KILL "$desk"
  again=""; for i in $(seq 30); do again="$(pid_of desk)"; [ -n "$again" ] && [ "$again" != "$desk" ] && break; sleep 1; done
  [ -n "$again" ] && [ "$again" != "$desk" ] || fail "the desk program is not back"
  test "$(pid_of control)" = "$control" && test "$(pid_of node)" = "$new" || fail "the other programs did not go on"
  # The display program killed: the others go on, and it is back.
  display="$(pid_of display)"; [ -n "$display" ] || fail "no display program"
  kill -KILL "$display"
  shown=""; for i in $(seq 30); do shown="$(pid_of display)"; [ -n "$shown" ] && [ "$shown" != "$display" ] && break; sleep 1; done
  [ -n "$shown" ] && [ "$shown" != "$display" ] || fail "the display program is not back"
  test "$(pid_of control)" = "$control" && test "$(pid_of desk)" = "$again" || fail "the other programs did not go on"
  # The switcher program killed: the others go on, and it is back.
  switcher="$(pid_of switcher)"; [ -n "$switcher" ] || fail "no switcher program"
  kill -KILL "$switcher"
  back=""; for i in $(seq 30); do back="$(pid_of switcher)"; [ -n "$back" ] && [ "$back" != "$switcher" ] && break; sleep 1; done
  [ -n "$back" ] && [ "$back" != "$switcher" ] || fail "the switcher program is not back"
  test "$(pid_of control)" = "$control" && test "$(pid_of display)" = "$shown" || fail "the other programs did not go on"
  # The server started (and restarted) without re-owning the machine'"'"'s folder or what a
  # separately installed Node keeps there.
  install -m 0660 -g idn /dev/null /run/idn-node/installed-node.lock
  systemctl restart vesper.service
  for i in $(seq 60); do curl -fsS http://127.0.0.1:5555/api/v1/site 2>/dev/null | grep -q "\"idnNode\":{\"mode\":\"hosted\"" && break; sleep 1; done
  test "$(stat -c "%U:%G %a" /run/idn-node)" = "root:idn 770" || fail "after a restart: /run/idn-node is $(stat -c "%U:%G %a" /run/idn-node)"
  test "$(stat -c "%U:%G %a" /run/idn-node/installed-node.lock)" = "root:idn 660" || fail "after a restart: the installed Node'"'"'s file is $(stat -c "%U:%G %a" /run/idn-node/installed-node.lock)"
  test -S /run/idn-node/node.sock || fail "no hosted Node socket after a restart"
  test "$(stat -c "%U" /run/idn-node/node.sock)" = vesper || fail "the socket is $(stat -c "%U:%G" /run/idn-node/node.sock)"
  echo "-- /run/idn-node not re-owned by the server'"'"'s restart"
  # The programs were killed above, but none may have crashed by itself.
  if journalctl -u vesper --no-pager -o cat --all | grep -A2 "panicked at"; then fail "a program of the server panicked"; fi
  if journalctl -u vesper --since "$new_since" --no-pager -o cat --all | grep -E "pairing code: [A-Z0-9-]{4,}( |$)"; then fail "the pairing code is in the log"; fi
  echo "-- log"; journalctl -u vesper --no-pager -o cat | grep -E "Started|renderer ready|listening|pairing code|ERROR|Error" | cut -c1-160
  echo "-- data"; ls /var/lib/vesper
  systemd-analyze security vesper.service --no-pager | tail -n 1
  # A display box (vesper-display enabled instead) survives apt remove + install: postrm
  # masks both units on remove, and postinst must unmask both again.
  systemctl disable --quiet --now vesper.service
  systemctl enable --quiet vesper-display.service
  apt-get remove -y -qq vesper >/dev/null
  apt-get install -y -qq --no-install-recommends -o Dpkg::Options::=--force-confold /tmp/vesper.deb /tmp/vesper-launcher.deb >/dev/null
  state="$(systemctl is-enabled vesper-display.service 2>/dev/null || true)"
  echo "-- display unit after remove + install: $state"; test "$state" = enabled
  launcher_up
  echo "-- launcher after remove + install: $(systemctl is-active vesper-launcher.service)"
  systemctl is-active --quiet vesper-launcher.service
  systemctl disable --quiet --now vesper-display.service
  systemctl enable --quiet vesper.service
  apt-get purge -y -qq vesper >/dev/null
  echo "-- after purge"; test -d /var/lib/vesper || fail "purge removed /var/lib/vesper"
  echo "/var/lib/vesper kept"
  # The Launcher alone (a display box, a control PC): still running, managing only itself.
  systemctl restart vesper-launcher.service
  launcher_up
  status="$(curl -fsS http://127.0.0.1:5556/launcher/v1/status)"
  echo "-- Launcher-only: $(systemctl is-active vesper-launcher.service), products: $(echo "$status" | grep -o "\"product\":\"[^\"]*\"" | tr "\n" " ")"
  if echo "$status" | grep -q "\"product\":\"vesper\""; then echo "the purged server is still a product"; exit 1; fi
  apt-get purge -y -qq vesper-launcher >/dev/null
  test ! -d /var/lib/vesper-launcher || fail "purge kept /var/lib/vesper-launcher"
  echo "-- Launcher purged: its state is gone"
'
mosaic_deb="$(newest vesper-mosaic-display || true)"
if [[ -n "$mosaic_deb" ]]; then
  mosaic_smoke "$mosaic_deb"
else
  echo "== no vesper-mosaic-display package next to $deb: its test skipped"
fi
echo "== smoke test passed"
