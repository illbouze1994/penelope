#!/bin/bash
# 配るMac版のzipそのものを、本物のMacで動かす。マイクは使わず、読み上げの声の録音から字幕が出るまでを見る。
# Runs the released Mac zip on a real Mac: opens the window, downloads the models, then turns recorded speech into subtitles.
# 使い方: scripts/try-mac.sh Penelope_Mac.zip 結果を置くフォルダ（空のMacで動かす。自分の設定があるMacでは止まる）
set -euo pipefail
[ "$(uname -sm)" = "Darwin arm64" ] || { echo "Apple Silicon のMacで動かしてください / needs an Apple Silicon Mac" >&2; exit 2; }
[ $# = 2 ] && [ -f "$1" ] || { echo "使い方 / usage: $0 Penelope_Mac.zip outdir" >&2; exit 2; }
H="$HOME/Library/Application Support/Penelope"; [ ! -e "$H" ] || { echo "もう設定があります / already set up: $H" >&2; exit 2; }
mkdir -p "$2"; O=$(cd "$2"; pwd); T=$(mktemp -d); A="$T/Penelope/Penelope.app"; B="$A/Contents/MacOS/Penelope"; P=
trap '[ -z "$P" ] || kill "$P" 2>/dev/null || true; pkill -f "$B" 2>/dev/null || true; cp "$H"/log*.txt "$O"/ 2>/dev/null || true' EXIT
sw_vers; sysctl -n machdep.cpu.brand_string hw.memsize
echo "== zip と署名"; ditto -x -k "$1" "$T"; codesign --verify --deep --strict "$A"; [ "$(lipo -archs "$B")" = arm64 ]
spctl -a -vv "$A" 2>&1 || echo "（公証がないので、ここは通らないのが正しい / expected: not notarized）"

# 窓を開き、部品のダウンロードと読み込みが終わるまで待つ。そのあと10秒、落ちずに動いているかを見る
window() {
  echo "== 窓: $1"; mkdir -p "$H/data"; printf '{"name":"Test","lang":"%s","v":1}' "$1" > "$H/data/settings.json"; open -n "$A"
  local i; for i in $(seq 180); do sleep 5; if grep -q '部品の準備' "$H/log.txt" 2>/dev/null; then break; fi; pgrep -f "$B" >/dev/null || { cat "$H/log.txt" || true; echo "途中で終わりました / exited" >&2; return 1; }; done
  grep '部品の準備' "$H/log.txt" || { cat "$H/log.txt"; echo "時間切れ / timed out" >&2; return 1; }
  sleep 10; pgrep -f "$B" >/dev/null || { cat "$H/log.txt"; echo "開いたあとに終わりました / exited" >&2; return 1; }
  screencapture -x "$O/window_$1.png" || echo "画面は撮れませんでした / no screenshot"; cp "$H/log.txt" "$O/log_$1.txt"
  pkill -f "$B"; for i in $(seq 20); do pgrep -f "$B" >/dev/null || return 0; sleep 1; done; echo "終わりません / did not quit" >&2; return 1
}
# 録音を聞かせ、訳の字幕に、あるはずの語が出るまで待つ
hear() {
  echo "== 録音から字幕: $1 → $2"; say -v "$3" -o "$T/$1.wav" --file-format=WAVE --data-format=LEI16@16000 "$4"
  "$B" --name Test --lang "$1" --read "$2" --models "$H/models" --club "$T/kai_$1" --data "$O/data_$1" --port 8090 --file "$T/$1.wav" > "$O/run_$1.txt" 2>&1 & P=$!
  local i t=; for i in $(seq 90); do sleep 2; kill -0 $P 2>/dev/null || { cat "$O/run_$1.txt"; echo "途中で終わりました / exited" >&2; return 1; }; t=$(curl -fs http://127.0.0.1:8090/text || true); if grep -qiE "$5" <<< "$t"; then sleep 3; break; fi; done
  curl -fs http://127.0.0.1:8090/text | tee "$O/text_$1.txt"; curl -fs http://127.0.0.1:8090/log.xliff > "$O/log_$1.xliff" || true; kill $P; wait $P 2>/dev/null || true; P=
  grep -qiE "$5" "$O/text_$1.txt" || { cat "$O/run_$1.txt"; echo "字幕に「$5」がありません / missing in the subtitles" >&2; return 1; }
}
window en; hear en ja Samantha "The meeting starts at three o'clock tomorrow afternoon." '会議|ミーティング'
window ja; hear ja en Kyoko "明日の会議は、午後三時に始まります。" 'meeting|conference'
echo "合格 / passed. マイク、Gatekeeperの警告、相手との接続は、ここでは見ていません / microphone, Gatekeeper and connections are not covered"
