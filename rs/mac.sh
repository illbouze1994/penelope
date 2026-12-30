#!/bin/bash
# Mac用（Apple Silicon）のビルド。Linux上で zig を使う
cd "$(dirname "$0")"; ROOT=$(cd ..; pwd); M=$ROOT/lib/mac; T=aarch64_apple_darwin
export SDKROOT=$M/sdk MACOSX_DEPLOYMENT_TARGET=14.2 CC_$T=$M/bin/arm-cc CXX_$T=$M/bin/arm-c++ AR_$T=$M/bin/ar RANLIB_$T=$M/bin/ranlib CARGO_TARGET_AARCH64_APPLE_DARWIN_LINKER=$M/bin/arm-link SHERPA_ONNX_LIB_DIR=$M/sh_arm64/sherpa_onnx/lib CMAKE_TOOLCHAIN_FILE_$T=$M/arm.cmake BINDGEN_EXTRA_CLANG_ARGS_$T="--target=arm64-apple-macos13 -isystem $M/zig/ziglang/lib/libc/include/any-darwin-any -isystem $M/zig/ziglang/lib/libc/include/aarch64-macos-none"
export CARGO_TARGET_AARCH64_APPLE_DARWIN_RUSTFLAGS="-C target-cpu=apple-m1"
cargo build --release --target aarch64-apple-darwin "$@"
