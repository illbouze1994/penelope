#!/bin/bash
# 日本語の聞き取りの部品（haas-gguf）を、Linux の配布用に組み立てる。できたものは lib/linux/haas/build/haas-gguf
set -euo pipefail
cd "$(dirname "$0")"; ROOT=$(cd ../..; pwd); D=$PWD/haas; C=e8764a8b01a3db66b1260eb43b424c3a3536828a
[ -d "$D/src/.git" ] || git clone -q https://github.com/third-intelligence/haas-asr "$D/src"; git -C "$D/src" checkout -q -f $C; git -C "$D/src" apply "$ROOT/lib/patches/haas-gguf-confidence.patch"
cmake -S "$D/src/ondevice/gguf" -B "$D/build" -DCMAKE_BUILD_TYPE=Release -DGGML_NATIVE=OFF -DGGML_AVX2=ON -DGGML_FMA=ON -DGGML_F16C=ON -DGGML_BMI2=ON -DGGML_OPENMP=OFF -DGGML_BLAS=OFF -DGGML_CUDA=OFF -DGGML_VULKAN=OFF -DCMAKE_EXE_LINKER_FLAGS="-static-libstdc++ -static-libgcc"
G=$D/build/_deps/ggml-src; [ -f "$G/.patched" ] || { patch -s -d "$G" -p1 < "$ROOT/lib/patches/ggml-1.2.0-haas-gguf.patch"; touch "$G/.patched"; }
cmake --build "$D/build" --target haas-gguf -j"$(nproc)"
