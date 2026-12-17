#!/usr/bin/env bash
# Downloads rclone, the program IDN's cloud backup runs (docs/PACKAGING.md, "rclone"), from
# rclone's official release, and checks it: IDN runs only the exact file it pins (its SHA-256,
# `idn_cloud::PINNED`, checked before each start), so a file that doesn't match is refused here
# and nothing is shipped. Shipped unchanged, with its MIT licence (packaging/RCLONE-NOTICE.txt).
#
#   packaging/fetch-rclone.sh linux-amd64|windows-amd64
#
# Unpacks into packaging/downloads/rclone-<platform>/ (gitignored, never committed) and prints
# the program's path. To move to a new rclone: only with a new IDN release that pins it; put its
# version and IDN's SHA-256 values below (IDN's CHANGELOG and docs/*-COMPONENTS.md name them).
set -euo pipefail

VERSION="v1.76.1"
declare -A PINNED=(
  # bin/rclone and bin\rclone.exe as IDN v0.4.32-Beta67 pins them.
  [linux-amd64]="61cf690cecc327eb3d9cfa0fcb2555f1a068c580ab59ae2bbd87f15ddd9c2192"
  [windows-amd64]="a85e45ea173c71fba29698c784a2af6173a3baafc522e67b409c3de6c4ad80c7"
)

platform="${1:-}"
[[ -n "${PINNED[$platform]:-}" ]] || { echo "usage: $0 linux-amd64|windows-amd64" >&2; exit 2; }
exe="rclone"
[[ $platform == windows-* ]] && exe="rclone.exe"
want="${PINNED[$platform]}"

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
downloads="$root/packaging/downloads"
dest="$downloads/rclone-$platform"
mkdir -p "$downloads"

if [[ -f "$dest/$exe" ]] && echo "$want  $dest/$exe" | sha256sum -c --status; then
  echo "$dest/$exe"
  exit 0
fi

name="rclone-$VERSION-$platform"
zip="$downloads/$name.zip"
# rclone's own download site; its GitHub release has the same archives.
curl -fsSL --retry 3 -o "$zip.part" "https://downloads.rclone.org/$VERSION/$name.zip"
# The archive against rclone's published SHA256SUMS, then the program against IDN's pin.
sums="$(curl -fsSL --retry 3 "https://downloads.rclone.org/$VERSION/SHA256SUMS")"
zip_sha="$(grep -E "  $name\.zip\$" <<<"$sums" | cut -d' ' -f1 || true)"
[[ -n $zip_sha ]] || { echo "error: $name.zip isn't in rclone's SHA256SUMS" >&2; rm -f -- "$zip.part"; exit 1; }
echo "$zip_sha  $zip.part" | sha256sum -c --status || { echo "error: $name.zip doesn't match rclone's SHA256SUMS" >&2; rm -f -- "$zip.part"; exit 1; }
mv "$zip.part" "$zip"

tmp="$downloads/rclone-$platform.unpack"
rm -rf -- "$tmp"
mkdir -p "$tmp"
(cd "$tmp" && python3 -I -m zipfile -e "$zip" .)
got="$(sha256sum "$tmp/$name/$exe" | cut -d' ' -f1)"
if [[ $got != "$want" ]]; then
  echo "error: $name/$exe is $got, not the file IDN pins ($want): not shipped" >&2
  rm -rf -- "$tmp" "$zip"
  exit 1
fi
rm -rf -- "$dest"
mkdir -p "$dest"
mv "$tmp/$name/$exe" "$dest/$exe"
chmod 0755 "$dest/$exe"
rm -rf -- "$tmp" "$zip"
echo "$dest/$exe"
