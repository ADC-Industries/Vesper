#!/usr/bin/env bash
# Cross-builds the Vesper Launcher for Windows (x86_64-pc-windows-gnu, MinGW-w64) on Linux,
# with its tray app, and packs its installer: packaging/out/vesper-launcher-<version>-setup.exe.
# (No IDN Node since 0.2.0: the Vesper server hosts the machine's Node.) Of IDN's programs it
# ships Vesper Camera's only: packaging/vesper-camera.sh.
#
#   packaging/windows/build-launcher.sh [--no-build]
#
# --no-build packs what is already built.
# Needs: rustup target x86_64-pc-windows-gnu, gcc-mingw-w64-x86-64, g++-mingw-w64-x86-64, nsis,
# npm (the Launcher's window is Oriel's web build's launcher.html: built here unless --no-build).
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
here="$root/packaging/windows"
target=x86_64-pc-windows-gnu
target_dir="${CARGO_TARGET_DIR:-$root/target}"
build=1
for arg in "$@"; do
  case "$arg" in
    --no-build) build=0 ;;
    *) echo "unknown option: $arg" >&2; exit 2 ;;
  esac
done
version="$(sed -n 's/^version = "\(.*\)"/\1/p' "$root/crates/vesper-launcher/Cargo.toml" | head -n1)"

if [[ $build == 1 ]]; then
  # C/C++ parts: MinGW-w64 with POSIX threads; the C and C++ runtimes linked in statically.
  export CC_x86_64_pc_windows_gnu=x86_64-w64-mingw32-gcc-posix
  export CXX_x86_64_pc_windows_gnu=x86_64-w64-mingw32-g++-posix
  export AR_x86_64_pc_windows_gnu=x86_64-w64-mingw32-ar
  export CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=x86_64-w64-mingw32-gcc-posix
  export CARGO_TARGET_X86_64_PC_WINDOWS_GNU_RUSTFLAGS="-C link-arg=-static-libgcc -C link-arg=-static-libstdc++ -C link-arg=-Wl,-Bstatic -C link-arg=-lwinpthread -C link-arg=-Wl,-Bdynamic"
  (cd "$root" && cargo build --release --locked --target "$target" -p vesper-launcher --bin vesper-launcher)
  # (The tray is its own workspace: built into the same target folder, where it is looked for.)
  (cd "$root/apps/launcher-tray/src-tauri" && cargo build --release --locked --target "$target" --target-dir "$target_dir")
  { [[ -d "$root/node_modules" ]] || (cd "$root" && npm ci --prefer-offline); } && (cd "$root/apps/oriel" && npm run build)
fi
camera_args=(windows-x64)
[[ $build == 1 ]] || camera_args+=(--no-build)
camera="$("$root/packaging/vesper-camera.sh" "${camera_args[@]}" | tail -n1)"

ui="$root/apps/oriel/dist"
[[ -f "$ui/launcher.html" ]] || { echo "missing $ui/launcher.html (npm run build in apps/oriel)" >&2; exit 1; }
rel="$target_dir/$target/release"
for f in "$rel/vesper-launcher.exe" "$rel/vesper-launcher-tray.exe"; do
  [[ -f "$f" ]] || { echo "missing $f (build first)" >&2; exit 1; }
done
# The WebView2 loader the tray needs next to it (webview2-com-sys's copy for the GNU target).
webview2="$(find "$rel" -path '*webview2-com-sys*' -name WebView2Loader.dll -path '*x64*' | head -n1)"
[[ -n "$webview2" ]] || webview2="$(find "$rel" -name WebView2Loader.dll | head -n1)"
[[ -f "$webview2" ]] || { echo "no WebView2Loader.dll in $rel" >&2; exit 1; }

out="$root/packaging/out"
stage="$out/windows-launcher"
rm -rf -- "$stage"
mkdir -p "$stage/licenses"
cp "$rel/vesper-launcher.exe" "$rel/vesper-launcher-tray.exe" "$stage/"
x86_64-w64-mingw32-strip "$stage/vesper-launcher.exe" "$stage/vesper-launcher-tray.exe"
cp "$webview2" "$stage/WebView2Loader.dll"
install -D -t "$stage/camera" "$camera/idn-display.exe" "$camera/idn_camera.dll"
cp "$root/apps/launcher-tray/src-tauri/icons/icon.ico" "$stage/vesper-launcher.ico"
cp "$here/launcher-task.ps1" "$stage/"
# The Launcher's window, served by its local API from ui\ next to vesper-launcher.exe: the
# build's launcher.html and the files that page needs (from the build's manifest).
while read -r f; do
  install -D -m 0644 "$ui/$f" "$stage/ui/$f"
done < <(node "$root/apps/oriel/scripts/page-files.mjs" "$ui" launcher.html)
"$root/packaging/launcher-channel.sh" "$here/launcher.json" "$stage/launcher.json"
cp "$root/COPYRIGHT" "$stage/licenses/COPYRIGHT.txt"
cp "$root/LICENSE-MIT" "$stage/licenses/LICENSE-MIT.txt"
cp "$root/LICENSE-APACHE" "$stage/licenses/LICENSE-APACHE.txt"
cp "$root/COPYRIGHT" "$stage/licenses/LICENSES.txt"

# Every DLL the programs import must be Windows' own or shipped next to them.
missing=0
for exe in "$stage"/*.exe "$stage"/camera/*; do
  while read -r dll; do
    lower="${dll,,}"
    if [[ -f "$(dirname "$exe")/$dll" ]]; then continue; fi
    case "$lower" in
      api-ms-win-*|kernel32.dll|user32.dll|gdi32.dll|advapi32.dll|ws2_32.dll|ntdll.dll|\
      bcrypt.dll|bcryptprimitives.dll|crypt32.dll|secur32.dll|ole32.dll|oleaut32.dll|shell32.dll|\
      userenv.dll|iphlpapi.dll|msvcrt.dll|ucrtbase.dll|dxgi.dll|d3d12.dll|d3dcompiler_47.dll|\
      opengl32.dll|winmm.dll|avrt.dll|propsys.dll|mmdevapi.dll|dwmapi.dll|uxtheme.dll|\
      setupapi.dll|cfgmgr32.dll|powrprof.dll|version.dll|shlwapi.dll|netapi32.dll|dnsapi.dll|\
      mswsock.dll|ncrypt.dll|rpcrt4.dll|synchronization.dll|comctl32.dll|imm32.dll|winhttp.dll|\
      hid.dll|dbghelp.dll|psapi.dll|wtsapi32.dll|mfplat.dll|mf.dll|mfreadwrite.dll|ksuser.dll|\
      combase.dll|pdh.dll|newdev.dll|odbc32.dll|mfsensorgroup.dll|xinput1_4.dll)
        ;;
      *) echo "$(basename "$exe") imports $dll, which is neither shipped nor part of Windows" >&2; missing=1 ;;
    esac
  done < <(x86_64-w64-mingw32-objdump -p "$exe" | sed -n 's/^\s*DLL Name: //p' | sort -u)
done
[[ $missing == 0 ]] || exit 1

setup="$out/vesper-launcher-${version}-setup.exe"
rm -f -- "$setup.channel"
makensis -V2 -DVERSION="$version" -DSTAGE="$stage" -DOUTFILE="$setup" "$here/vesper-launcher.nsi"
# The release channel the installer's launcher.json starts on, beside it: scripts/release.sh
# refuses to publish it in the other channel (R12 B6-1).
python3 -I -c 'import json,sys; print(json.load(open(sys.argv[1], encoding="utf-8")).get("github", {}).get("channel", "stable"))' \
  "$stage/launcher.json" > "$setup.channel"
echo "$setup"
