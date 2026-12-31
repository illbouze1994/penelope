#!/bin/bash
# 配布物をClamAVで調べる。1件でも見つかれば不合格。使い方: scripts/scan-dist.sh Penelope_Windows.zip Penelope_Mac.zip penelope_*.deb …
# Scans release packages with ClamAV. Any detection fails, except entries in clamav-allow.toml.
set -euo pipefail
[ $# -gt 0 ] || { echo "使い方 / usage: $0 file.zip…" >&2; exit 2; }
F=(); for f in "$@"; do [ -f "$f" ] || { echo "ありません / not found: $f" >&2; exit 2; }; F+=("$(realpath "$f")"); done
cd "$(dirname "$0")/.."; command -v clamscan >/dev/null || { echo "clamscan がありません。 apt install clamav clamav-freshclam" >&2; exit 2; }
DB=${CLAMAV_DB:-$PWD/.tools/clamav}; mkdir -p "$DB"; T=$(mktemp -d); trap 'rm -rf "$T"' EXIT
# 定義は毎回新しくする。取れなければ、古い定義で通さずに止まる
printf 'DatabaseMirror database.clamav.net\nDatabaseDirectory %s\n' "$DB" > "$T/fresh.conf"; [ "$(id -u)" != 0 ] || echo 'DatabaseOwner root' >> "$T/fresh.conf"
freshclam --config-file="$T/fresh.conf" --stdout
clamscan --version -d "$DB"
# 展開した中身も1つずつ調べる
Z=(); n=0; for f in "${F[@]}"; do case $f in *.zip) Z+=("$f");; *) # Linux のパッケージ。deb は中の書庫も開く
  command -v bsdtar >/dev/null || { echo "bsdtar がありません。 apt install libarchive-tools" >&2; exit 2; }; d=$T/x/linux$n; n=$((n+1)); mkdir -p "$d"; LC_ALL=C.UTF-8 bsdtar -xf "$f" -C "$d"; for i in "$d"/data.tar*; do [ ! -f "$i" ] || { mkdir "$d/data"; LC_ALL=C.UTF-8 bsdtar -xf "$i" -C "$d/data"; }; done;; esac; done
[ ${#Z[@]} -eq 0 ] || python3 -I scripts/unzip_safe.py "$T/x" "${Z[@]}"
r=0; clamscan -d "$DB" -r --infected --max-filesize=2000M --max-scansize=2000M --max-files=200000 --max-recursion=30 --alert-exceeds-max=yes "${F[@]}" "$T/x" > "$T/out.txt" || r=$?
cat "$T/out.txt"; [ $r -le 1 ] || { echo "clamscan が失敗しました / failed ($r)" >&2; exit 1; }
python3 -I scripts/clamav_gate.py "$T/out.txt" clamav-allow.toml
