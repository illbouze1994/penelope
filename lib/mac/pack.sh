#!/bin/bash
# Mac用の配るフォルダを作る。本、買った辞書、録音、記録、設定は入れない
[ -d "$(dirname "$0")/../../rs/kisoku/private/rules" ] || { echo "本物の規則がありません。配布版は作れません" >&2; exit 1; }
set -e; M=$(cd "$(dirname "$0")"; pwd); ROOT=$(cd "$M/../.."; pwd); P=${PENELOPE_MODELS:-$HOME/m}; D=/tmp/mac/Penelope; rm -rf /tmp/mac; A=$D/Penelope.app/Contents; mkdir -p $A/{MacOS,Frameworks,Resources/models} "$D/Licenses"
grep -q -a -- --confidence $M/haas/haas-gguf || { echo "haas-gguf に patches/haas-gguf-confidence.patch が当たっていません" >&2; exit 1; }
cp $ROOT/rs/target/aarch64-apple-darwin/release/dokushokai $A/MacOS/Penelope; llvm-strip-18 -S -x $A/MacOS/Penelope; cp $M/haas/haas-gguf $A/MacOS/; llvm-strip-18 -S -x $A/MacOS/haas-gguf; chmod 755 $A/MacOS/*
cp $M/sh_arm64/sherpa_onnx/lib/{libonnxruntime,libsherpa-onnx-c-api}.dylib $A/Frameworks/
R=$A/Resources/models; mkdir -p $R/{sense,parakeet,parakeet3,e5}; cp $P/vad.onnx $R/; for m in sense parakeet parakeet3; do cp $P/$m/tokens.txt $R/$m/; done; cp $P/e5/model.json $R/e5/
cp $M/Penelope.icns $A/Resources/; cp $M/Info.plist $A/; printf 'APPL????' > $A/PkgInfo
cp $M/licenses/* "$D/Licenses/"; cp -r "$D/Licenses" $A/Resources/; cp "$M/はじめに.txt" "$M/Read me first.txt" "$ROOT/rs/dokusho/mihon/哲学の見本辞書.csv" "$D/"
$M/cs/bin/rcodesign sign $D/Penelope.app > /tmp/sign.log 2>&1
