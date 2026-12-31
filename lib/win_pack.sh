#!/bin/bash
# Windows用の配るフォルダを作る。本、買った辞書、録音、記録、設定、モデルは入れない（モデルは最初に開いたときに公開元から取る）
[ -d "$(dirname "$0")/../rs/kisoku/private/rules" ] || { echo "本物の規則がありません。配布版は作れません" >&2; exit 1; }
set -e; D=/tmp/winpk/Penelope; rm -rf /tmp/winpk; mkdir -p $D/models/{sense,parakeet,parakeet3,e5}; ROOT=$(cd "$(dirname "$0")/.."; pwd); P=${PENELOPE_MODELS:-$HOME/m}
cp $ROOT/rs/target/x86_64-pc-windows-gnu/release/dokushokai.exe $D/Penelope.exe; x86_64-w64-mingw32-strip $D/Penelope.exe
S=$1; for f in WebView2Loader.dll haas-gguf.exe onnxruntime.dll sherpa-onnx-c-api.dll; do cp $(find $S -name $f | head -1) $D/; done
grep -q -a -- --confidence $D/haas-gguf.exe || { echo "haas-gguf に patches/haas-gguf-confidence.patch が当たっていません" >&2; exit 1; }
cp $P/vad.onnx $D/models/; for m in sense parakeet parakeet3; do cp $P/$m/tokens.txt $D/models/$m/; done; cp $P/e5/model.json $D/models/e5/
cp -r $ROOT/lib/mac/licenses $D/Licenses; python3 $ROOT/lib/mac/lic.py x86_64-pc-windows-gnu "$D/Licenses/Rust crates.txt"; cp $ROOT/rs/dokusho/mihon/哲学の見本辞書.csv $D/
cp $ROOT/lib/win_ja.txt $D/はじめに.txt; cp $ROOT/lib/win_en.txt "$D/Read me first.txt"
