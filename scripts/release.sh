#!/bin/bash
# 手元で全部の検査を通し、合格したものだけを下書きのReleaseに置く。公開は GitHub の「Release」ワークフローが、もう一度調べてから行う。
# Runs every check locally, then uploads the packages to a draft release. The Release workflow scans them again before publishing.
# 使い方: scripts/release.sh Penelope_Windows.zip Penelope_Mac.zip
set -euo pipefail
F=(); for f in "$@"; do F+=("$(realpath "$f")"); done; [ ${#F[@]} -gt 0 ] || { echo "使い方 / usage: $0 file.zip…" >&2; exit 2; }
cd "$(dirname "$0")/.."; V=$(sed -n 's/^version = "\(.*\)"/\1/p' rs/Cargo.toml | head -1)
[ -z "$(git status --porcelain)" ] || { echo "コミットしていない変更があります / uncommitted changes" >&2; exit 1; }
git fetch -q origin; [ "$(git rev-parse HEAD)" = "$(git rev-parse origin/main)" ] || { echo "main と同じではありません / not at origin/main" >&2; exit 1; }
[ -d rs/kisoku/private/rules ] || { echo "本物の規則がありません / the real rules are missing" >&2; exit 1; }
bash scripts/check.sh; bash scripts/scan-dist.sh "${F[@]}"
S=$(mktemp -d); trap 'rm -rf "$S"' EXIT; for f in "${F[@]}"; do (cd "$(dirname "$f")"; sha256sum "$(basename "$f")"); done > "$S/SHA256SUMS.txt"; cat "$S/SHA256SUMS.txt"
gh release create "v$V" --draft --target "$(git rev-parse HEAD)" --title "Penelope $V" --generate-notes "${F[@]}" "$S/SHA256SUMS.txt"
echo "下書きに置きました。公開するには: gh workflow run release.yml -f tag=v$V"
