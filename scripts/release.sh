#!/usr/bin/env bash
# Builds, signs and publishes one release of a Vesper product on GitHub (docs/PACKAGING.md,
# "Releases"):
#
#   scripts/release.sh <product> <version> [--beta] [--dry-run] [--no-build] [--windows-only]
#
#   <product>   server | oriel | site-manager | transept | cantor | launcher | mosaic-display
#   <version>   the product's version (what its sources say; refused otherwise)
#   --beta      a beta: published as a GitHub pre-release (the "beta" channel)
#   --dry-run   everything but publishing: builds, signs, writes the manifest, prints the
#               gh command it would run
#   --no-build  packages already in packaging/out/ (built by the scripts below)
#   --windows-only  only the Windows packages: Linux machines keep the previous release (the
#               checkers take the newest release with a package for their platform)
#
# One release line per product on one repository, told apart by the tag's prefix:
# server-v<version>, oriel-v<version>, site-manager-v<version> (Vesper Site Manager),
# transept-v<version> (Vesper Transept, the livestream switcher app), cantor-v<version> (Vesper Cantor | Live, the live sound desk app), launcher-v<version>, mosaic-display-v<version> (Vesper Mosaic Display, the
# display box program: a .deb and a Windows installer). (The idn-node-v
# line of earlier releases is retired: the server hosts the machine's IDN Node since 0.2.0.)
#
# Packages come from the existing scripts: packaging/linux/build-deb.sh (the .debs),
# packaging/windows/build-server.sh, build-launcher.sh and build-mosaic-display.sh (the Windows
# installers),
# packaging/oriel/build.sh linux|windows (Oriel), packaging/site-manager/build.sh linux|windows
# (Site Manager), packaging/transept/build.sh linux|windows
# (Transept), packaging/cantor/build.sh linux|windows (Cantor). Each asset is signed with the release
# automation key in minisign's format, with the trusted comment the Launcher checks
# ("vesper-package product=… version=… platform=…", crates/vesper-releases/src/package.rs), and
# described in manifest.json (product, version, channel; per asset its product, platform, file,
# size and SHA-256). The assets, their .minisig files and the manifest are put together in
# packaging/out/release/<tag>/ and published with `gh release create`.
#
# Environment:
#   VESPER_RELEASE_REPO   the GitHub repository (default ADC-Industries/Vesper)
#   VESPER_RELEASE_KEY    the private signing key (default ~/.config/vesper-release/vesper-automation.key);
#                         only its path is passed to minisign, nothing here reads it
#   MINISIGN              the minisign program (default: ~/.local/bin/minisign, else on PATH)
#   VESPER_PACKAGES_DIR   where the packages are (default packaging/out; with --no-build)
#   VESPER_RELEASE_NOTE   a sentence or two added to the release's notes on GitHub
#
# The tag is made by GitHub on the repository's default branch: publish the code first.
set -euo pipefail
umask 022

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
repo="${VESPER_RELEASE_REPO:-ADC-Industries/Vesper}"
key="${VESPER_RELEASE_KEY:-$HOME/.config/vesper-release/vesper-automation.key}"
pubkey="$root/packaging/keys/vesper-automation.pub"
minisign="${MINISIGN:-}"
if [[ -z "$minisign" ]]; then
  if [[ -x "$HOME/.local/bin/minisign" ]]; then minisign="$HOME/.local/bin/minisign"; else minisign="minisign"; fi
fi
out="${VESPER_PACKAGES_DIR:-$root/packaging/out}"
target_dir="${CARGO_TARGET_DIR:-$root/target}"

usage() { echo "usage: $0 server|oriel|site-manager|transept|cantor|launcher|mosaic-display <version> [--beta] [--dry-run] [--no-build] [--windows-only]" >&2; exit 2; }
[[ $# -ge 2 ]] || usage
product="$1"; version="$2"; shift 2
beta=0; dry=0; build=1; winonly=0
for arg in "$@"; do
  case "$arg" in
    --beta) beta=1 ;;
    --dry-run) dry=1 ;;
    --no-build) build=0 ;;
    # Only the Windows packages (a fix in Windows packaging alone). The checkers pick, per
    # platform, the newest release with a package for it, so Linux machines stay on the
    # previous release.
    --windows-only) winonly=1 ;;
    *) echo "unknown option: $arg" >&2; usage ;;
  esac
done
[[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+([-~][0-9A-Za-z.]+)?$ ]] \
  || { echo "\"$version\" isn't a version (1.2.3, 1.2.3-beta1)" >&2; exit 2; }
channel=stable; [[ $beta == 1 ]] && channel=beta
# The Launcher's packages start on this channel (packaging/launcher-channel.sh).
export VESPER_RELEASE_CHANNEL=$channel

cargo_version() { sed -n 's/^version = "\(.*\)"/\1/p' "$root/crates/$1/Cargo.toml" | head -n1; }
arch_platform() { case "$1" in amd64) echo linux-x86_64 ;; arm64) echo linux-aarch64 ;; *) echo "linux-$1" ;; esac; }

# The newest revision of a .deb in packaging/out ($1: the file name up to the revision, e.g.
# vesper_0.2.0). Only "$1-<revision>_amd64.deb" with a numeric revision (what build-deb.sh
# writes) counts: the glob alone also matches a pre-release of the same base version left in
# packaging/out (vesper_0.2.0-beta1-2_amd64.deb), which sort -V would put last.
newest_deb() {
  local f base rev best="" best_rev=-1
  while IFS= read -r f; do
    [[ -n "$f" ]] || continue
    base="$(basename "$f")"
    rev="${base#"$1-"}"; rev="${rev%_amd64.deb}"
    [[ "$base" == "$1-${rev}_amd64.deb" && "$rev" =~ ^[0-9]+$ ]] || continue
    if (( 10#$rev > best_rev )); then best="$f"; best_rev=$((10#$rev)); fi
  done < <(compgen -G "$out/$1-*_amd64.deb" || true)
  [[ -n "$best" ]] || { echo "no $1-<revision>_amd64.deb in $out (build first, or drop --no-build)" >&2; exit 1; }
  printf '%s' "$best"
}

# What the sources say, and the tag's version (a "~" can't be in a git tag).
case "$product" in
  server) name="Vesper"; want="$(cargo_version vesper-server)" ;;
  launcher) name="Vesper Launcher"; want="$(cargo_version vesper-launcher)" ;;
  mosaic-display) name="Vesper Mosaic Display"; want="$(cargo_version vesper-mosaic-display)" ;;
  oriel) name="Vesper Oriel"; want="$(sed -n 's/^  "version": "\(.*\)",/\1/p' "$root/apps/oriel/src-tauri/tauri.conf.json" | head -n1)" ;;
  site-manager) name="Vesper Site Manager"; want="$(sed -n 's/^  "version": "\(.*\)",/\1/p' "$root/apps/site-manager/src-tauri/tauri.conf.json" | head -n1)" ;;
  transept) name="Vesper Transept"; want="$(sed -n 's/^  "version": "\(.*\)",/\1/p' "$root/apps/transept/src-tauri/tauri.conf.json" | head -n1)" ;;
  cantor) name="Vesper Cantor | Live"; want="$(sed -n 's/^  "version": "\(.*\)",/\1/p' "$root/apps/cantor/src-tauri/tauri.conf.json" | head -n1)" ;;
  *) usage ;;
esac
[[ "$version" == "$want" ]] \
  || { echo "$product's sources are at $want, not $version: change the version there first" >&2; exit 1; }
tag="$product-v${version//\~/-}"

if [[ $build == 1 ]]; then
  [[ "$out" == "$root/packaging/out" ]] || { echo "VESPER_PACKAGES_DIR needs --no-build" >&2; exit 2; }
  case "$product" in
    server)
      [[ $winonly == 1 ]] || "$root/packaging/linux/build-deb.sh"
      "$root/packaging/windows/build-server.sh" ;;
    launcher)
      [[ $winonly == 1 ]] || "$root/packaging/linux/build-deb.sh"
      "$root/packaging/windows/build-launcher.sh" ;;
    mosaic-display)
      [[ $winonly == 1 ]] || "$root/packaging/linux/build-deb.sh" --only vesper-mosaic-display
      "$root/packaging/windows/build-mosaic-display.sh" ;;
    oriel)
      [[ $winonly == 1 ]] || "$root/packaging/oriel/build.sh" linux
      "$root/packaging/oriel/build.sh" windows ;;
    site-manager)
      [[ $winonly == 1 ]] || "$root/packaging/site-manager/build.sh" linux
      "$root/packaging/site-manager/build.sh" windows ;;
    transept)
      [[ $winonly == 1 ]] || "$root/packaging/transept/build.sh" linux
      "$root/packaging/transept/build.sh" windows ;;
    cantor)
      [[ $winonly == 1 ]] || "$root/packaging/cantor/build.sh" linux
      "$root/packaging/cantor/build.sh" windows ;;
  esac
fi

# The assets: "source file|published name|signed product|platform".
arch="$(dpkg --print-architecture 2>/dev/null || echo amd64)"
linux="$(arch_platform "$arch")"
assets=()
add_deb() { # $1: package name, $2: signed product
  [[ $winonly == 1 ]] && return 0
  local f name; f="$(newest_deb "$1_$version")"
  # GitHub renames an asset with a "~" in its name (0.3.8~beta21 → 0.3.8.beta21), and the
  # checkers look files up by the manifest's names: publish it under GitHub's spelling. apt
  # takes the version from inside the package, the signature's comment keeps the real one.
  name="$(basename "$f")"; name="${name//\~/.}"
  assets+=("$f|$name|$2|$linux")
}
case "$product" in
  server)
    add_deb vesper vesper
    assets+=("$out/vesper-server-$version-setup.exe|vesper-server-$version-setup.exe|vesper|windows-x86_64") ;;
  launcher)
    # (The tray is in the Launcher's package: no vesper-launcher-tray package after 0.2.0.)
    add_deb vesper-launcher vesper-launcher
    assets+=("$out/vesper-launcher-$version-setup.exe|vesper-launcher-$version-setup.exe|vesper-launcher|windows-x86_64") ;;
  mosaic-display)
    add_deb vesper-mosaic-display vesper-mosaic-display
    assets+=("$out/vesper-mosaic-display-$version-setup.exe|vesper-mosaic-display-$version-setup.exe|vesper-mosaic-display|windows-x86_64") ;;
  oriel)
    # Tauri's names have a space; GitHub would rename them, so they are published without one.
    if [[ $winonly == 0 ]]; then
      assets+=("$out/Vesper Oriel_${version}_amd64.deb|vesper-oriel_${version}_amd64.deb|vesper-oriel|$linux")
      assets+=("$out/Vesper Oriel_${version}_amd64.AppImage|vesper-oriel_${version}_amd64.AppImage|vesper-oriel|$linux-appimage")
    fi
    assets+=("$out/Vesper Oriel_${version}_x64-setup.exe|vesper-oriel_${version}_x64-setup.exe|vesper-oriel|windows-x86_64") ;;
  site-manager)
    # As Oriel's: Tauri's names, published without the space.
    if [[ $winonly == 0 ]]; then
      assets+=("$out/Vesper Site Manager_${version}_amd64.deb|vesper-site-manager_${version}_amd64.deb|vesper-site-manager|$linux")
      assets+=("$out/Vesper Site Manager_${version}_amd64.AppImage|vesper-site-manager_${version}_amd64.AppImage|vesper-site-manager|$linux-appimage")
    fi
    assets+=("$out/Vesper Site Manager_${version}_x64-setup.exe|vesper-site-manager_${version}_x64-setup.exe|vesper-site-manager|windows-x86_64") ;;
  transept)
    # As Oriel's: Tauri's names, published without the space.
    if [[ $winonly == 0 ]]; then
      assets+=("$out/Vesper Transept_${version}_amd64.deb|vesper-transept_${version}_amd64.deb|vesper-transept|$linux")
      assets+=("$out/Vesper Transept_${version}_amd64.AppImage|vesper-transept_${version}_amd64.AppImage|vesper-transept|$linux-appimage")
    fi
    assets+=("$out/Vesper Transept_${version}_x64-setup.exe|vesper-transept_${version}_x64-setup.exe|vesper-transept|windows-x86_64") ;;
  cantor)
    # As Oriel's: Tauri's names, published without the space.
    if [[ $winonly == 0 ]]; then
      assets+=("$out/Vesper Cantor_${version}_amd64.deb|vesper-cantor_${version}_amd64.deb|vesper-cantor|$linux")
      assets+=("$out/Vesper Cantor_${version}_amd64.AppImage|vesper-cantor_${version}_amd64.AppImage|vesper-cantor|$linux-appimage")
    fi
    assets+=("$out/Vesper Cantor_${version}_x64-setup.exe|vesper-cantor_${version}_x64-setup.exe|vesper-cantor|windows-x86_64") ;;
esac
for a in "${assets[@]}"; do
  f="${a%%|*}"
  [[ -f "$f" ]] || { echo "missing $f (build first, or drop --no-build)" >&2; exit 1; }
  IFS='|' read -r _ file _ _ <<< "$a"
  # Only names GitHub keeps as they are (it renames others, and the manifest would be wrong).
  [[ "$file" =~ ^[A-Za-z0-9][A-Za-z0-9._-]*$ ]] || { echo "\"$file\" would be renamed by GitHub" >&2; exit 1; }
done

# The Launcher's packages start on the release channel they were built for (its
# launcher.json, packaging/launcher-channel.sh): never published in the other one, which
# --no-build or a package rebuilt by another release could otherwise do (R12 B6-1). The .deb's
# /etc/vesper/launcher.json is read; the Windows installer's channel is in the
# <installer>.channel file build-launcher.sh writes beside it.
json_channel() { python3 -I -c 'import json,sys; print(json.load(sys.stdin).get("github", {}).get("channel", "stable"))'; }
if [[ $product == launcher ]]; then
  for a in "${assets[@]}"; do
    f="${a%%|*}"
    case "$f" in
      *.deb)
        built="$(dpkg-deb --fsys-tarfile "$f" | tar -xO ./etc/vesper/launcher.json | json_channel)" \
          || { echo "can't read /etc/vesper/launcher.json in $f" >&2; exit 1; } ;;
      *.exe)
        [[ -f "$f.channel" ]] \
          || { echo "$f has no $(basename "$f").channel beside it (built before it was recorded): build it again" >&2; exit 1; }
        built="$(tr -d '[:space:]' < "$f.channel")" ;;
      *) continue ;;
    esac
    [[ "$built" == "$channel" ]] \
      || { echo "$(basename "$f") was built for the $built channel, not $channel: build it again for this release (drop --no-build, or set VESPER_RELEASE_CHANNEL=$channel for the build scripts)" >&2; exit 1; }
  done
fi

command -v "$minisign" > /dev/null || { echo "minisign not found ($minisign)" >&2; exit 1; }
[[ -f "$key" ]] || { echo "no signing key at the configured path" >&2; exit 1; }

stage="$out/release/$tag"
rm -rf -- "$stage"
mkdir -p "$stage"
manifest_rows=()
for a in "${assets[@]}"; do
  IFS='|' read -r src file signed platform <<< "$a"
  cp -- "$src" "$stage/$file"
  comment="vesper-package product=$signed version=$version platform=$platform"
  # Only the key's path goes to minisign; stdin closed so a passphrase prompt can't hang.
  "$minisign" -S -s "$key" -m "$stage/$file" -x "$stage/$file.minisig" -t "$comment" < /dev/null > /dev/null
  "$minisign" -V -q -p "$pubkey" -m "$stage/$file" -x "$stage/$file.minisig" > /dev/null \
    || { echo "the signature of $file doesn't verify with $pubkey" >&2; exit 1; }
  size="$(stat -c %s "$stage/$file")"
  sha="$(sha256sum "$stage/$file" | cut -d' ' -f1)"
  manifest_rows+=("$signed|$platform|$file|$size|$sha")
  echo "signed $file ($comment)"
done

python3 -I - "$stage/manifest.json" "$product" "$name" "$version" "$channel" "$tag" "${manifest_rows[@]}" <<'EOF'
import json, sys
path, product, name, version, channel, tag, *rows = sys.argv[1:]
assets = []
for r in rows:
    p, platform, file, size, sha = r.split("|")
    assets.append({"product": p, "platform": platform, "file": file,
                   "size": int(size), "sha256": sha, "signature": file + ".minisig"})
with open(path, "w") as f:
    json.dump({"format": 1, "product": product, "name": name, "version": version,
               "channel": channel, "tag": tag, "assets": assets}, f, indent=2)
    f.write("\n")
EOF

files=("$stage/manifest.json")
for a in "${assets[@]}"; do
  IFS='|' read -r _ file _ _ <<< "$a"
  files+=("$stage/$file" "$stage/$file.minisig")
done
title="$name ${version}"
[[ $beta == 1 ]] && title="$title (beta)"
notes="$name $version."
[[ $winonly == 1 ]] && notes+=" Windows only: Linux stays on the previous release."
# (On Linux the Launcher's package carries its tray since 0.2.0's separate vesper-launcher-tray
# package, which installing it replaces: said once in the Launcher's notes.)
[[ $product == launcher ]] && notes+=" On Linux, vesper-launcher carries the tray (no vesper-launcher-tray package any more: installing vesper-launcher replaces it)."
# What this release brings, in a sentence or two, from the one who publishes it.
[[ -n "${VESPER_RELEASE_NOTE:-}" ]] && notes+=" $VESPER_RELEASE_NOTE"
notes+=" Every file is signed with the Vesper release key (minisign; \`.minisig\` beside it, public key in packaging/keys/vesper-automation.pub); manifest.json lists each file's platform, size and SHA-256."
cmd=(gh release create "$tag" --repo "$repo" --title "$title" --notes "$notes")
[[ $beta == 1 ]] && cmd+=(--prerelease)
cmd+=("${files[@]}")

if [[ $dry == 1 ]]; then
  echo "dry run: would publish $tag ($channel) to $repo with:"
  printf '  %q' "${cmd[@]}"; echo
  echo "the release's files are in $stage"
  exit 0
fi
if gh release view "$tag" --repo "$repo" > /dev/null 2>&1; then
  echo "$repo already has a release $tag" >&2
  exit 1
fi
"${cmd[@]}"
