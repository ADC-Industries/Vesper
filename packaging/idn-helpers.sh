#!/usr/bin/env bash
# Builds and stages IDN's helper programs the Vesper server ships in IDN's programs folder
# (docs/PACKAGING.md, "IDN's helper programs"): IDN Voice's channels as sources and its in-ear
# feeds, and the Site Manager's site media, run `idn-codec`; IDN's library and the offline
# desk's MP3/Opus/FLAC exports run FFmpeg's `ffmpeg` and `ffprobe`. IDN looks for them in its
# programs folder only (docs/HOSTING.md, "IDN's programs beside yours").
#
#   packaging/idn-helpers.sh linux-x64 [--no-build]
#   packaging/idn-helpers.sh windows-x64 [--no-build]   (cross-built: MinGW-w64, as the server;
#                                                        packaging/windows/cross-env.sh)
#
# `idn-codec` is built from the pinned IDN release (the tag in Vesper's Cargo.lock: the
# checkout cargo made of it, found with `cargo metadata`), with IDN's own Cargo.lock and IDN's
# documented command (`cargo build --release -p idn-ffmpeg --bins --features gpu,sound`; the
# package has one program, `idn-codec`), against the FFmpeg it ships with: BtbN's LGPL-only
# shared FFmpeg 8.1 (packaging/linux/fetch-ffmpeg.sh, packaging/windows/fetch-ffmpeg.sh). FFmpeg's
# `ffmpeg` and `ffprobe` come unchanged from that same build, never built here.
#
# Output, in $CARGO_TARGET_DIR/idn-helpers/<platform>/ (default target/):
#   linux-x64    bin/idn-codec bin/ffmpeg bin/ffprobe, lib/ (FFmpeg's libraries under their
#                sonames: the programs find them at $ORIGIN/../lib), FFMPEG-LICENSE.txt.
#                Installed as /usr/lib/vesper/idn/{bin,lib}.
#   windows-x64  idn-codec.exe ffmpeg.exe ffprobe.exe: installed beside vesper.exe, whose
#                folder is IDN's programs folder on Windows and already holds FFmpeg's DLLs.
# The build itself goes to $CARGO_TARGET_DIR/idn-helpers-build (its own folder: IDN's lock and
# another FFmpeg than the workspace's, so nothing of the server's build is rebuilt).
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
stage="$target_dir/idn-helpers/$platform"

if [[ $platform == linux-x64 ]]; then
  ffmpeg="$("$root/packaging/linux/fetch-ffmpeg.sh")"
else
  "$root/packaging/windows/fetch-ffmpeg.sh" >&2
  ffmpeg="$root/packaging/downloads/ffmpeg-win64"
fi

if [[ $platform == linux-x64 ]]; then
  built="$build_dir/release/idn-codec"
else
  built="$build_dir/$rust_target/release/idn-codec.exe"
fi

if [[ $build == 1 ]]; then
  # IDN's workspace at the pinned tag: the git checkout cargo made for Vesper's Cargo.lock.
  manifest="$(cd "$root" && cargo metadata --format-version 1 --locked | python3 -I -c '
import json, sys
for p in json.load(sys.stdin)["packages"]:
    if p["name"] == "idn-ffmpeg":
        print(p["manifest_path"]); print(p["id"]); break
')"
  crate_manifest="$(sed -n 1p <<<"$manifest")"
  [[ -f $crate_manifest ]] || { echo "error: idn-ffmpeg isn't in Vesper's dependencies" >&2; exit 1; }
  echo "idn-codec from $(sed -n 2p <<<"$manifest")" >&2
  idn_ws="$(cd "$(dirname "$crate_manifest")/../.." && pwd)"
  grep -q '^\[workspace\]' "$idn_ws/Cargo.toml" || { echo "error: $idn_ws isn't IDN's workspace" >&2; exit 1; }
  args=(--manifest-path "$idn_ws/Cargo.toml" --locked --release -p idn-ffmpeg --bin idn-codec
        --features gpu,sound --target-dir "$build_dir")
  [[ -n $rust_target ]] && args+=(--target "$rust_target")
  # FFmpeg: the build it ships with (headers, and libraries linked by soname / import library).
  export FFMPEG_DIR="$ffmpeg"
  # Windows: MinGW-w64, the static runtimes and bindgen's target, as the server's build has them.
  [[ $platform == windows-x64 ]] && source "$root/packaging/windows/cross-env.sh"
  if [[ $platform == linux-x64 ]]; then
    # FFmpeg from lib/ beside bin/ (IDN's layout, docs/LINUX-COMPONENTS.md), never the
    # system's: the program's own run path, on the final link only (cargo rustc), so nothing
    # else is rebuilt for it. DT_RPATH (not RUNPATH), as BtbN's ffmpeg has it: it also holds
    # for the libraries' own dependencies (libavdevice, loaded at run time, needs libavfilter).
    cargo rustc "${args[@]}" -- -C 'link-arg=-Wl,--disable-new-dtags,-rpath,$ORIGIN/../lib'
  else
    cargo build "${args[@]}"
  fi
fi
[[ -f $built ]] || { echo "missing $built (build first)" >&2; exit 1; }

rm -rf -- "$stage"
if [[ $platform == linux-x64 ]]; then
  mkdir -p "$stage/bin" "$stage/lib"
  install -m 0755 "$built" "$stage/bin/idn-codec"
  strip --strip-unneeded "$stage/bin/idn-codec"
  # FFmpeg's programs and libraries unchanged (not stripped): the real files under their
  # sonames, no development links.
  install -m 0755 "$ffmpeg/bin/ffmpeg" "$ffmpeg/bin/ffprobe" "$stage/bin/"
  for so in "$ffmpeg"/lib/lib*.so.*.*; do
    real="$(basename "$so")"
    soname="$(readelf -d "$so" | sed -n 's/.*(SONAME).*\[\(.*\)\]/\1/p')"
    [[ -n $soname ]] || { echo "error: $real has no soname" >&2; exit 1; }
    install -m 0644 "$so" "$stage/lib/$soname"
  done
  install -m 0644 "$ffmpeg/LICENSE.txt" "$stage/FFMPEG-LICENSE.txt"
  # Each program finds its libraries in lib/ and nothing is missing.
  for p in idn-codec ffmpeg ffprobe; do
    readelf -d "$stage/bin/$p" | grep -q '(RPATH).*\$ORIGIN/\.\./lib' \
      || { echo "error: $p doesn't look for FFmpeg in \$ORIGIN/../lib" >&2; exit 1; }
    if env -u LD_LIBRARY_PATH ldd "$stage/bin/$p" | grep -q 'not found'; then
      env -u LD_LIBRARY_PATH ldd "$stage/bin/$p" | grep 'not found' >&2
      echo "error: $p needs a library that is neither shipped nor on this machine" >&2
      exit 1
    fi
    if env -u LD_LIBRARY_PATH ldd "$stage/bin/$p" | grep -E 'libav|libsw' \
      | grep -vF -e "$stage/lib/" -e "$stage/bin/../lib/" | grep -q .; then
      echo "error: $p takes FFmpeg from outside its lib/ folder" >&2
      exit 1
    fi
  done
  "$stage/bin/ffprobe" -hide_banner -version > /dev/null
  "$stage/bin/idn-codec" --help > /dev/null 2>&1 || "$stage/bin/idn-codec" help > /dev/null 2>&1 \
    || { echo "error: idn-codec doesn't start" >&2; exit 1; }
else
  mkdir -p "$stage"
  cp "$built" "$stage/idn-codec.exe"
  x86_64-w64-mingw32-strip "$stage/idn-codec.exe"
  cp "$ffmpeg/bin/ffmpeg.exe" "$ffmpeg/bin/ffprobe.exe" "$stage/"
fi
echo "$stage"
