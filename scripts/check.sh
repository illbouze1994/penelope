#!/bin/bash
# 手元とCIで同じ検査を回す。使い方: scripts/check.sh [guard|osv|kisoku|dokusho|app]…  （何も書かなければ全部）
# Runs the same checks locally and in CI. With no arguments, runs all of them.
set -euo pipefail
cd "$(dirname "$0")/.."; ROOT=$PWD
# 公開しないものが混ざっていないか
guard() {
  local bad; bad=$(git ls-files --cached --others --exclude-standard | grep -E '^rs/kisoku/(private|rules|tables)/|\.(gguf|onnx|exe|dll|dylib|zip|xliff|wav|pem|key)$|(^|/)\.env' || true)
  [ -z "$bad" ] || { printf '公開しないものが混ざっています / must not be committed:\n%s\n' "$bad" >&2; return 1; }
}
# 知られている弱点。High以上は不合格、それより下は一覧に出すだけ。外すときは osv-scanner.toml に理由と期限を書く
osv() {
  local b=.tools/osv-scanner-2.8.1; mkdir -p .tools
  if [ ! -x $b ]; then curl -fsSL --retry 3 -o $b.part https://github.com/google/osv-scanner/releases/download/v2.8.1/osv-scanner_linux_amd64; echo "57f5f728d1d2e5fe74c38e9e900d3ce707316b206360cfc3a798eb997d183b1f  $b.part" | sha256sum -c --quiet -; chmod +x $b.part; mv $b.part $b; fi
  local r=0; $b scan source --config osv-scanner.toml --offline-vulnerabilities --download-offline-databases --format json --output-file .tools/osv.json -L rs/Cargo.lock -L rs/dokusho/Cargo.lock -L rs/kisoku/Cargo.lock || r=$?
  [ $r -le 1 ] || { echo "osv-scanner が失敗しました / failed ($r)" >&2; return 1; }  # 1 は「見つかった」
  python3 -I scripts/osv_gate.py .tools/osv.json
}
t() { (cd "$1"; CARGO_TARGET_DIR=$ROOT/rs/target cargo test --release --locked); }
kisoku() { rm -f rs/kisoku/tests/private_*.rs; for f in rs/kisoku/private/tests/*.rs; do [ -f "$f" ] && cp "$f" "rs/kisoku/tests/private_$(basename "$f")"; done; t rs/kisoku; }
dokusho() { t rs/dokusho; }
app() { bash scripts/setup.sh linux; LD_LIBRARY_PATH=$ROOT/lib/sherpa-linux/sherpa_onnx/lib t rs; }
[ $# -gt 0 ] || set -- guard osv kisoku dokusho app
for s in "$@"; do case $s in guard|osv|kisoku|dokusho|app) echo "== $s"; $s;; *) echo "知らない名前です / unknown check: $s" >&2; exit 2;; esac; done
echo "合格 / passed: $*"
