#!/usr/bin/env bash
# Downloads the bundled Bible translations from their public-domain sources, checks each text
# against its pinned SHA-256, and converts them into Vesper's translation format (.vbible).
#
#   scripts/fetch-scripture.sh [<out dir>]
#
# Downloads go to $SCRIPTURE_DOWNLOAD_DIR (default target/scripture-download/), the converted
# files to <out dir> (default $CARGO_TARGET_DIR/scripture, else target/scripture/), with
# SOURCES.txt recording where each text came from and its licence. Neither is committed.
# The pin is the text's (in a zip: its *_vpl.txt), not the zip's: eBible packs its zips again
# every few days with the same text.
# A source that can't be reached, or whose text no longer matches its pin, is skipped with a
# warning, the others are still converted, and the exit code is 1: a release never goes out
# with a translation missing unnoticed. SCRIPTURE_ALLOW_MISSING=1 makes it 0 while at least one
# translation is there (a build without the network).
# To pick up an updated text, compare it with the last release's and change its pin here.
#
# Needs: curl, unzip, sha256sum, cargo (builds vesper-scripture-convert).
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
target_dir="${CARGO_TARGET_DIR:-$root/target}"
out="${1:-$target_dir/scripture}"
dl="${SCRIPTURE_DOWNLOAD_DIR:-$root/target/scripture-download}"
mkdir -p "$dl" "$out"

# id | url | sha256 of the text | kind (vpl in a zip, or tsv) | name | licence
sources=(
  "KJV|https://ebible.org/Scriptures/eng-kjv_vpl.zip|75924cc273a68e7c890f819df17a3c2ecf70360da0acbbbb57e30b5724c6309a|vpl|King James Version|Public domain (in the United Kingdom, Crown patent)"
  "ASV|https://ebible.org/Scriptures/eng-asv_vpl.zip|8924ef74086d572425b1e335f531c7c529a561969e5c851e456b84c2ce6ad858|vpl|American Standard Version (1901)|Public domain"
  "WEB|https://ebible.org/Scriptures/eng-web_vpl.zip|1bb33b7f94b54c8dc57a38c6f105672c8757339915c5ff52e9db10e852338b21|vpl|World English Bible|Public domain"
  "BSB|https://bereanbible.com/bsb.txt|2ac3af1de52d4e68261cba91d85c320b7eadc6560e830d99e591767b8ff5ca96|tsv|Berean Standard Bible|Public domain (dedicated by its translators, 2023)"
)

(cd "$root" && cargo build -q -p vesper-scripture --bin vesper-scripture-convert)
convert="$target_dir/debug/vesper-scripture-convert"

missing=()
{
  echo "Bundled Bible translations: sources and licences (written by scripts/fetch-scripture.sh)"
  echo
} > "$out/SOURCES.txt.new"
for s in "${sources[@]}"; do
  IFS='|' read -r id url sha kind name license <<< "$s"
  file="$dl/$(basename "$url")"
  text="$dl/$id.txt"
  pinned() { [[ -f "$text" ]] && echo "$sha  $text" | sha256sum --quiet -c - >/dev/null 2>&1; }
  if ! pinned; then
    rm -f -- "$file.part"
    if ! curl -fsSL --retry 2 --connect-timeout 20 -o "$file.part" "$url"; then
      echo "warning: $id: could not download $url; skipped" >&2
      missing+=("$id"); continue
    fi
    mv -- "$file.part" "$file"
    case "$kind" in
      vpl) unzip -p "$file" '*_vpl.txt' > "$text" || true ;;
      tsv) [[ "$file" -ef "$text" ]] || cp -- "$file" "$text" ;;
    esac
    if ! pinned; then
      got="$(sha256sum "$text" | cut -d' ' -f1)"
      echo "warning: $id: the text at $url changed (SHA-256 $got, pinned $sha); skipped. Check it and update the pin." >&2
      rm -f -- "$text"
      missing+=("$id"); continue
    fi
  fi
  "$convert" --kind "$kind" --input "$text" --out "$out" --id "$id" --name "$name" \
    --license "$license" --source "$url"
  printf '%s  %s\n    %s\n    SHA-256 %s\n    %s\n\n' "$id" "$name" "$url" "$sha" "$license" \
    >> "$out/SOURCES.txt.new"
done
mv -- "$out/SOURCES.txt.new" "$out/SOURCES.txt"

if (( ${#missing[@]} )); then
  echo "not bundled this time: ${missing[*]}" >&2
  # (An older run's file would be bundled without its source being checked.)
  for id in "${missing[@]}"; do rm -f -- "$out/$id.vbible"; done
fi
compgen -G "$out/*.vbible" > /dev/null || { echo "no translation converted" >&2; exit 1; }
echo "translations in $out"
if (( ${#missing[@]} )) && [[ "${SCRIPTURE_ALLOW_MISSING:-}" != 1 ]]; then
  echo "a translation is missing (SCRIPTURE_ALLOW_MISSING=1 goes on without it)" >&2
  exit 1
fi
