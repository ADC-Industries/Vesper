#!/usr/bin/env bash
# Downloads the pinned LGPL-only, shared FFmpeg build for IDN's helper programs on Linux
# (docs/PACKAGING.md, "IDN's helper programs") and unpacks it into
# packaging/downloads/ffmpeg-linux64/ (gitignored, never committed).
#
# Only IDN's helpers use it (`idn-codec`, built against it, and its `ffmpeg` / `ffprobe`
# programs, shipped unchanged in /usr/lib/vesper/idn/): the Vesper server itself keeps
# Ubuntu's FFmpeg (owner, 2026-12-15: an exception for IDN's helpers alone).
#
# Source: BtbN's FFmpeg-Builds (https://github.com/BtbN/FFmpeg-Builds), "lgpl-shared" variant
# (no GPL components: shared libraries with their sonames, headers, ffmpeg and ffprobe), the
# same month-end autobuild as the Windows pin (packaging/windows/fetch-ffmpeg.sh) and the
# same family IDN's own Linux components carry (BtbN's LGPL FFmpeg 8.1). To move the pin,
# move both scripts to one newer month-end autobuild: put its `linux64-lgpl-shared-<major>`
# URL and SHA-256 below (the release's API lists each asset's digest).
set -euo pipefail

URL="https://github.com/BtbN/FFmpeg-Builds/releases/download/autobuild-2026-10-31-12-59/ffmpeg-n8.1.3-27-g8dca1586f4-linux64-lgpl-shared-8.1.tar.xz"
SHA256="493e89a48da02b9a7d217b60f7f60c3c917c9bed73459d8a106e5e987da082ef"

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
downloads="$root/packaging/downloads"
tarball="$downloads/$(basename "$URL")"
dest="$downloads/ffmpeg-linux64"

mkdir -p "$downloads"
if [[ ! -f "$tarball" ]] || ! echo "$SHA256  $tarball" | sha256sum -c --status; then
  echo "Downloading $(basename "$URL")" >&2
  curl -fsSL --retry 3 -o "$tarball.part" "$URL"
  echo "$SHA256  $tarball.part" | sha256sum -c --status \
    || { echo "error: $(basename "$URL") doesn't match its pin" >&2; rm -f -- "$tarball.part"; exit 1; }
  mv "$tarball.part" "$tarball"
fi

if [[ ! -f "$dest/.pin" ]] || [[ "$(cat "$dest/.pin")" != "$SHA256" ]]; then
  tmp="$downloads/ffmpeg-linux64.unpack"
  rm -rf -- "$tmp"
  mkdir -p "$tmp"
  # No owners or modes from the archive beyond the user's own.
  tar -xJf "$tarball" -C "$tmp" --no-same-owner --no-same-permissions
  rm -rf -- "$dest"
  # The tarball holds one top folder (ffmpeg-n8.1…-lgpl-shared-8.1/) with bin/ include/ lib/.
  mv "$tmp"/*/ "$dest"
  rm -rf -- "$tmp"
  echo "$SHA256" > "$dest/.pin"
fi

# Refuse a build with GPL parts (the configure line is in every library's licence string).
if grep -a -q -- '--enable-gpl' "$dest"/lib/libavcodec.so.*; then
  echo "error: $dest is a GPL build" >&2
  exit 1
fi
echo "$dest"
