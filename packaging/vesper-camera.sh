#!/usr/bin/env bash
# Builds and stages what Vesper Camera runs (docs/PACKAGING.md, "Vesper Camera"): IDN's program
# `idn-display`, and for Windows the camera's media source `idn_camera.dll`, which Windows' camera
# service loads (registered by the Launcher's installer).
#
#   packaging/vesper-camera.sh linux-x64 [--no-build]
#   packaging/vesper-camera.sh windows-x64 [--no-build]   (cross-built: MinGW-w64)
#
# Built from the pinned IDN release (the tag in Vesper's Cargo.lock: the checkout cargo made of
# it), with IDN's own Cargo.lock, as packaging/idn-helpers.sh builds idn-codec, and in the same
# build folder. Neither links FFmpeg (checked here): nothing of FFmpeg is shipped with them.
#
# Output, in $CARGO_TARGET_DIR/vesper-camera/<platform>/ (default target/):
#   linux-x64    idn-display (installed as /usr/lib/vesper-launcher/idn-display)
#   windows-x64  idn-display.exe idn_camera.dll (installed in the Launcher's camera\ folder)
set -euo pipefail

platform="${1:-}"
build=1
[[ "${2:-}" == "--no-build" ]] && build=0
case "$platform" in
  linux-x64) rust_target="" ;;
  windows-x64) rust_target="x86_64-pc-windows-gnu" ;;
  *) echo "usage: $0 linux-x64|windows-x64 [--no-build]" >&2; exit 2 ;;
esac

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
target_dir="${CARGO_TARGET_DIR:-$root/target}"
build_dir="$target_dir/idn-helpers-build"
stage="$target_dir/vesper-camera/$platform"
# The camera's name and class id, for both builds below.
source "$root/packaging/vesper-camera.env"
export IDN_CAMERA_NAME="$VESPER_CAMERA_NAME" IDN_CAMERA_CLSID="$VESPER_CAMERA_CLSID"

if [[ $platform == linux-x64 ]]; then
  built=("$build_dir/release/idn-display")
else
  built=("$build_dir/$rust_target/release/idn-display.exe" "$build_dir/$rust_target/release/idn_camera.dll")
fi

if [[ $build == 1 ]]; then
  manifest="$(cd "$root" && cargo metadata --format-version 1 --locked | python3 -I -c '
import json, sys
for p in json.load(sys.stdin)["packages"]:
    if p["name"] == "idn-open-protocol":
        print(p["manifest_path"]); print(p["id"]); break
')"
  crate_manifest="$(sed -n 1p <<<"$manifest")"
  [[ -f $crate_manifest ]] || { echo "error: idn-open-protocol isn't in Vesper's dependencies" >&2; exit 1; }
  echo "idn-display from $(sed -n 2p <<<"$manifest")" >&2
  idn_ws="$(cd "$(dirname "$crate_manifest")/../.." && pwd)"
  grep -q '^\[workspace\]' "$idn_ws/Cargo.toml" || { echo "error: $idn_ws isn't IDN's workspace" >&2; exit 1; }
  args=(--manifest-path "$idn_ws/Cargo.toml" --locked --release --target-dir "$build_dir")
  if [[ -n $rust_target ]]; then
    args+=(--target "$rust_target")
    # MinGW-w64 and the static runtimes, as the server's build has them.
    ffmpeg="$root/packaging/downloads/ffmpeg-win64"
    source "$root/packaging/windows/cross-env.sh"
    cargo build "${args[@]}" -p idn-camera-source
  fi
  cargo build "${args[@]}" -p idn-display --bin idn-display
fi
for f in "${built[@]}"; do
  [[ -f $f ]] || { echo "missing $f (build first)" >&2; exit 1; }
done

rm -rf -- "$stage"
mkdir -p "$stage"
if [[ $platform == linux-x64 ]]; then
  install -m 0755 "${built[0]}" "$stage/idn-display"
  strip --strip-unneeded "$stage/idn-display"
  libs="$(ldd "$stage/idn-display")"
  grep 'not found' <<<"$libs" >&2 && { echo "error: idn-display needs a library that isn't on this machine" >&2; exit 1; }
else
  cp "${built[@]}" "$stage/"
  x86_64-w64-mingw32-strip "$stage/idn-display.exe" "$stage/idn_camera.dll"
  libs="$(x86_64-w64-mingw32-objdump -p "$stage/idn-display.exe" "$stage/idn_camera.dll")"
fi
if grep -qiE 'libav|libsw|avcodec|avformat|swscale' <<<"$libs"; then
  echo "error: this IDN release's idn-display links FFmpeg: ship its files too (packaging/idn-helpers.sh)" >&2
  exit 1
fi
echo "$stage"
