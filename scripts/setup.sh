#!/bin/bash
# 組み立てに要る外部の部品を取ってくる。どれも照合値を確かめ、違えば止まる。 使い方: scripts/setup.sh [linux] [windows] [mac]
# Fetches the third-party parts needed for a build. Every download is checked against a pinned SHA-256.
set -euo pipefail
cd "$(dirname "$0")/.."; ROOT=$PWD; T=$(mktemp -d); trap 'rm -rf "$T"' EXIT
get() { curl -fsSL --retry 3 -o "$T/$1" "$2"; echo "$3  $T/$1" | sha256sum -c --quiet - ; }
wheel() { [ -d "$2/sherpa_onnx/lib" ] && return; get "$1.whl" "$3" "$4"; mkdir -p "$2"; python3 -I -c 'import sys,zipfile; z=zipfile.ZipFile(sys.argv[1]); [z.extract(n,sys.argv[2]) for n in z.namelist() if n.startswith("sherpa_onnx/lib/")]' "$T/$1.whl" "$2"; }

# lib/sys: crates.io の llama-cpp-sys-2 の中の llama.cpp を、公開元の v1.0.0 に入れ替えて、パッチを当てる
if [ ! -f lib/sys/.ready2 ]; then  # パッチを増やしたら、番号も変える。前に用意したものを作り直させるため
  rm -rf lib/sys
  get sys.crate https://static.crates.io/crates/llama-cpp-sys-2/llama-cpp-sys-2-0.1.161.crate e9bea77fde41bbc15a278891cd5edd2ba07c5260d162614b41080ba1f100b39b
  get llama.tgz https://codeload.github.com/ggml-org/llama.cpp/tar.gz/refs/tags/v1.0.0 3f5f750e36326aea4d65c7623e7d597a33e395d65f4d76e5e0532171f252532b
  mkdir -p lib/sys "$T/llama"; tar xzf "$T/sys.crate" -C lib/sys --strip-components=1; tar xzf "$T/llama.tgz" -C "$T/llama" --strip-components=1
  rm -rf lib/sys/llama.cpp; mv "$T/llama" lib/sys/llama.cpp
  patch -s -d lib/sys -p1 < lib/patches/llama-cpp-sys-2-0.1.161.patch; patch -s -d lib/sys/llama.cpp -p1 < lib/patches/llama.cpp-1.0.0.patch; patch -s -d lib/sys/llama.cpp -p1 < lib/patches/llama.cpp-1.0.0-hrm-text.patch
  touch lib/sys/.ready2
fi

P=https://files.pythonhosted.org/packages
for t in "${@:-linux}"; do case $t in
  linux) wheel linux lib/sherpa-linux $P/eb/49/72fc824414b42d3f0729f9b6ed7f43c1c506b085b0f927f6217ebcbe6c02/sherpa_onnx_core-2.0.4-py3-none-manylinux2014_x86_64.whl 085a997fd0d12f1b0dcc98c72dfeed8127be31d88399fb28122c524cb4585698;;
  windows) wheel win lib/sherpa-win $P/17/1c/c257f40d17c228c627961f7d65fbb2aa4397c7393cb6779b99eeb32f9947/sherpa_onnx_core-2.0.4-py3-none-win_amd64.whl c4ae7a06bedc35b52f1278c2dbddd5d33758ae0573a11357bcf87577c8502574;;
  mac) wheel mac lib/mac/sh_arm64 $P/23/9b/28d6b76762ced68a3f90328b14117edece2e833f276526b4ef24a1d1197e/sherpa_onnx_core-2.0.4-py3-none-macosx_11_0_arm64.whl e5ee190b0ec1ffb00b8bacb1b4b3aed1ad6ae4d4d16b9a4f245244cfe9c18e4a;;
  *) echo "知らない名前です / unknown target: $t" >&2; exit 2;; esac; done
echo "準備ができました / ready"
