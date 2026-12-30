#!/bin/bash
# Windows用のビルド（Linux上で）
cd "$(dirname "$0")"; ROOT=$(cd ..; pwd); W=$ROOT/lib/sherpa-win/sherpa_onnx/lib
export CC_x86_64_pc_windows_gnu=x86_64-w64-mingw32-gcc-posix CXX_x86_64_pc_windows_gnu=x86_64-w64-mingw32-g++-posix AR_x86_64_pc_windows_gnu=x86_64-w64-mingw32-ar CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=x86_64-w64-mingw32-g++-posix SHERPA_ONNX_LIB_DIR=$W BINDGEN_EXTRA_CLANG_ARGS_x86_64_pc_windows_gnu="--target=x86_64-w64-mingw32 -I/usr/x86_64-w64-mingw32/include" CMAKE_TOOLCHAIN_FILE_x86_64_pc_windows_gnu=$ROOT/lib/mingw.cmake
cargo build --release --target x86_64-pc-windows-gnu
