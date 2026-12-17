# The environment for cross-building for Windows (x86_64-pc-windows-gnu, MinGW-w64) on Linux,
# sourced by packaging/windows/build-server.sh and packaging/idn-helpers.sh windows-x64:
# FFmpeg's pinned LGPL build to link, MinGW-w64's compilers and linker, the C and C++ runtimes
# linked statically, bindgen's target. Needs $root, $target_dir and $ffmpeg set.

# FFmpeg: link the pinned build's import libraries (lib/), bindings from its headers.
export FFMPEG_DIR="$ffmpeg"
# C/C++ parts (cpal, wgpu's helpers, …): MinGW-w64 with POSIX threads.
export CC_x86_64_pc_windows_gnu=x86_64-w64-mingw32-gcc-posix
export CXX_x86_64_pc_windows_gnu=x86_64-w64-mingw32-g++-posix
export AR_x86_64_pc_windows_gnu=x86_64-w64-mingw32-ar
export CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=x86_64-w64-mingw32-gcc-posix
# The C and C++ runtimes linked in statically: no libgcc/libstdc++/libwinpthread DLLs to ship.
# A crate that asks for the C++ runtime as a library (`-lstdc++`, e.g. whisper-rs-sys) would
# get MinGW's import library (libstdc++.dll.a) beside the static one: a folder holding only
# libstdc++.a, searched first, makes that link static too.
static_cxx="$target_dir/mingw-static-cxx"
mkdir -p "$static_cxx"
ln -sf "$(x86_64-w64-mingw32-g++-posix -print-file-name=libstdc++.a)" "$static_cxx/libstdc++.a"
export CARGO_TARGET_X86_64_PC_WINDOWS_GNU_RUSTFLAGS="-L native=$static_cxx -C link-arg=-static-libgcc -C link-arg=-static-libstdc++ -C link-arg=-Wl,-Bstatic -C link-arg=-lwinpthread -C link-arg=-Wl,-Bdynamic"
# Bindings: MinGW's <windows.h> pulls in clang's <immintrin.h>, whose AMX tile types
# (packed and 64-byte aligned) bindgen can't lay out in Rust. FFmpeg's API doesn't use
# them, so their headers are skipped by defining their include guards.
amx_guards="$(grep -l '_tile1024i' "$(clang -print-resource-dir)"/include/*.h \
  | xargs -r grep -h -m1 -o '^#define __[A-Z0-9_]*_H\b' | sed 's/^#define /-D/' | tr '\n' ' ')"
export BINDGEN_EXTRA_CLANG_ARGS_x86_64_pc_windows_gnu="--target=x86_64-w64-mingw32 $amx_guards"
