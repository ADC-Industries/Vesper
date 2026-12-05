#!/usr/bin/env bash
# Cross-builds Vesper Mosaic Display (the display box program) for Windows
# (x86_64-pc-windows-gnu, MinGW-w64) on Linux and packs its installer:
# packaging/out/vesper-mosaic-display-<version>-setup.exe.
#
#   packaging/windows/build-mosaic-display.sh [--no-build] [--fake-stage]
#
# --no-build packs what is already built. --fake-stage packs empty stand-ins for the program and
# FFmpeg's DLLs (no cross-build, no FFmpeg download): checks the installer script compiles, as
# the tests do for the other installers; the result can't be installed.
# Needs: rustup target x86_64-pc-windows-gnu, gcc-mingw-w64-x86-64, g++-mingw-w64-x86-64,
# clang (bindgen), nsis, curl. FFmpeg: the pinned LGPL shared build (fetch-ffmpeg.sh), of which
# only the DLLs the program needs are shipped (its decoders: owner decision 4,
# docs/MOSAIC-DISPLAY-PLAN.md).
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
here="$root/packaging/windows"
target=x86_64-pc-windows-gnu
target_dir="${CARGO_TARGET_DIR:-$root/target}"
build=1
fake=0
for arg in "$@"; do
  case "$arg" in
    --no-build) build=0 ;;
    --fake-stage) fake=1; build=0 ;;
    *) echo "unknown option: $arg" >&2; exit 2 ;;
  esac
done
version="$(sed -n 's/^version = "\(.*\)"/\1/p' "$root/crates/vesper-mosaic-display/Cargo.toml" | head -n1)"
ffmpeg="$root/packaging/downloads/ffmpeg-win64"

if [[ $fake == 0 ]]; then
  "$here/fetch-ffmpeg.sh"
fi
if [[ $build == 1 ]]; then
  # FFmpeg: link the pinned build's import libraries (lib/), bindings from its headers.
  export FFMPEG_DIR="$ffmpeg"
  # C/C++ parts: MinGW-w64 with POSIX threads; the C and C++ runtimes linked in statically
  # (as build-server.sh does).
  export CC_x86_64_pc_windows_gnu=x86_64-w64-mingw32-gcc-posix
  export CXX_x86_64_pc_windows_gnu=x86_64-w64-mingw32-g++-posix
  export AR_x86_64_pc_windows_gnu=x86_64-w64-mingw32-ar
  export CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=x86_64-w64-mingw32-gcc-posix
  static_cxx="$target_dir/mingw-static-cxx"
  mkdir -p "$static_cxx"
  ln -sf "$(x86_64-w64-mingw32-g++-posix -print-file-name=libstdc++.a)" "$static_cxx/libstdc++.a"
  export CARGO_TARGET_X86_64_PC_WINDOWS_GNU_RUSTFLAGS="-L native=$static_cxx -C link-arg=-static-libgcc -C link-arg=-static-libstdc++ -C link-arg=-Wl,-Bstatic -C link-arg=-lwinpthread -C link-arg=-Wl,-Bdynamic"
  # Bindings: MinGW's <windows.h> pulls in clang's AMX headers, which bindgen can't lay out
  # (see build-server.sh); FFmpeg's API doesn't use them.
  amx_guards="$(grep -l '_tile1024i' "$(clang -print-resource-dir)"/include/*.h \
    | xargs -r grep -h -m1 -o '^#define __[A-Z0-9_]*_H\b' | sed 's/^#define /-D/' | tr '\n' ' ')"
  export BINDGEN_EXTRA_CLANG_ARGS_x86_64_pc_windows_gnu="--target=x86_64-w64-mingw32 $amx_guards"
  (cd "$root" && cargo build --release --locked --target "$target" -p vesper-mosaic-display --bin vesper-mosaic-display)
fi
exe="$target_dir/$target/release/vesper-mosaic-display.exe"

out="$root/packaging/out"
stage="$out/windows-mosaic-display"
rm -rf -- "$stage"
mkdir -p "$stage/licenses" "$stage/launcher.d"
if [[ $fake == 1 ]]; then
  : > "$stage/vesper-mosaic-display.exe"
  : > "$stage/avcodec-62.dll"
  printf 'stand-in\n' > "$stage/licenses/FFMPEG-LICENSE.txt"
else
  [[ -f "$exe" ]] || { echo "missing $exe (build first)" >&2; exit 1; }
  cp "$exe" "$stage/vesper-mosaic-display.exe"
  x86_64-w64-mingw32-strip "$stage/vesper-mosaic-display.exe"
  cp "$ffmpeg/LICENSE.txt" "$stage/licenses/FFMPEG-LICENSE.txt"
fi
cp "$root/apps/control/src-tauri/icons/icon.ico" "$stage/vesper-mosaic-display.ico"
cp "$here/vesper-mosaic-display-task.ps1" "$stage/"
cp "$here/launcher.d/vesper-mosaic-display.json" "$stage/launcher.d/"
cp "$root/COPYRIGHT" "$stage/licenses/COPYRIGHT.txt"
cp "$root/LICENSE-MIT" "$stage/licenses/LICENSE-MIT.txt"
cp "$root/LICENSE-APACHE" "$stage/licenses/LICENSE-APACHE.txt"
cp "$here/FFMPEG-NOTICE.txt" "$stage/licenses/FFMPEG-NOTICE.txt"
{
  cat "$root/COPYRIGHT"
  printf '\n\n'
  cat "$here/FFMPEG-NOTICE.txt"
} > "$stage/licenses/LICENSES.txt"

if [[ $fake == 0 ]]; then
  # FFmpeg's DLLs the program needs, and the ones those need (not the whole build: no
  # avfilter, avdevice or tools a display box never uses). Every other DLL it imports must be
  # Windows' own.
  queue=("$stage/vesper-mosaic-display.exe")
  missing=0
  while ((${#queue[@]})); do
    f="${queue[0]}"; queue=("${queue[@]:1}")
    while read -r dll; do
      lower="${dll,,}"
      [[ -f "$stage/$dll" ]] && continue
      if [[ -f "$ffmpeg/bin/$dll" ]]; then
        cp "$ffmpeg/bin/$dll" "$stage/"
        queue+=("$stage/$dll")
        continue
      fi
      case "$lower" in
        api-ms-win-*|kernel32.dll|user32.dll|gdi32.dll|advapi32.dll|ws2_32.dll|ntdll.dll|\
        bcrypt.dll|bcryptprimitives.dll|crypt32.dll|secur32.dll|ole32.dll|oleaut32.dll|shell32.dll|\
        userenv.dll|iphlpapi.dll|msvcrt.dll|ucrtbase.dll|dxgi.dll|d3d12.dll|d3dcompiler_47.dll|\
        opengl32.dll|winmm.dll|avrt.dll|propsys.dll|mmdevapi.dll|dwmapi.dll|uxtheme.dll|\
        setupapi.dll|cfgmgr32.dll|powrprof.dll|version.dll|shlwapi.dll|netapi32.dll|dnsapi.dll|\
        mswsock.dll|ncrypt.dll|rpcrt4.dll|synchronization.dll|comctl32.dll|imm32.dll|winhttp.dll|\
        hid.dll|dbghelp.dll|psapi.dll|wtsapi32.dll|mfplat.dll|mf.dll|mfreadwrite.dll|ksuser.dll|\
        combase.dll|pdh.dll|newdev.dll|odbc32.dll|d3d11.dll|d3d9.dll|dxva2.dll|mfsensorgroup.dll|xinput1_4.dll|\
        dwrite.dll|d2d1.dll|msimg32.dll|usp10.dll)
          ;;
        *) echo "$(basename "$f") imports $dll, which is neither shipped nor part of Windows" >&2; missing=1 ;;
      esac
    done < <(x86_64-w64-mingw32-objdump -p "$f" | sed -n 's/^\s*DLL Name: //p' | sort -u)
  done
  [[ $missing == 0 ]] || exit 1
  compgen -G "$stage/avcodec-*.dll" > /dev/null \
    || { echo "vesper-mosaic-display.exe doesn't import FFmpeg's avcodec: check the build" >&2; exit 1; }
  # Only an LGPL build's DLLs (fetch-ffmpeg.sh checks the download; this checks what ships).
  if grep -a -q -- '--enable-gpl' "$stage"/av*.dll; then
    echo "error: a shipped FFmpeg DLL is a GPL build" >&2
    exit 1
  fi
fi

# One checked File per program file (upgrade-steps.nsh's InstallFile): an installation that
# can't write one of them fails, naming it, instead of keeping the old one.
for f in "$stage/vesper-mosaic-display.exe" "$stage"/*.dll; do
  printf '!insertmacro InstallFile "%s"\n' "$(basename "$f")"
done > "$stage/program-files.nsh"

setup="$out/vesper-mosaic-display-${version}-setup.exe"
[[ $fake == 1 ]] && setup="$out/vesper-mosaic-display-fake-setup.exe"
makensis -V2 -DVERSION="$version" -DSTAGE="$stage" -DOUTFILE="$setup" "$here/vesper-mosaic-display.nsi"
echo "$setup"
