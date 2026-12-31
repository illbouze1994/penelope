#!/bin/bash
# Linux用の配るファイルを作る: Arch系（.pkg.tar.zst）、Debian系（.deb）、Fedora と openSUSE（.rpm）、そのほか（.tar.gz）。
# 本、買った辞書、録音、記録、設定、モデルは入れない（モデルは最初に開いたときに公開元から取る）。使い方: pack.sh 出力先
[ -d "$(dirname "$0")/../../rs/kisoku/private/rules" ] || { echo "本物の規則がありません。配布版は作れません" >&2; exit 1; }
set -euo pipefail; umask 022; export LC_ALL=C.UTF-8
O=$(mkdir -p "$1"; cd "$1"; pwd); cd "$(dirname "$0")"; L=$PWD; ROOT=$(cd ../..; pwd); P=${PENELOPE_MODELS:-$HOME/m}; V=$(sed -n 's/^version = "\(.*\)"/\1/p' "$ROOT/rs/Cargo.toml" | head -1); N=penelope; URL=https://github.com/illbouze1994/penelope
export SOURCE_DATE_EPOCH=${SOURCE_DATE_EPOCH:-$(git -c safe.directory='*' -C "$ROOT" log -1 --format=%ct)}
T=$(mktemp -d); trap 'rm -rf "$T"' EXIT; R=$T/root; A=$R/usr/lib/$N; D=$R/usr/share/doc/$N; S=$ROOT/lib/sherpa-linux/sherpa_onnx/lib
# 中身
mkdir -p "$A"/models/{sense,parakeet,parakeet3,e5} "$D" "$R"/usr/bin "$R"/usr/share/applications "$R"/usr/share/icons/hicolor/{scalable,256x256}/apps
grep -q -a -- --confidence "$L/haas/build/haas-gguf" || { echo "haas-gguf に patches/haas-gguf-confidence.patch が当たっていません" >&2; exit 1; }
install -m755 "$ROOT/rs/target-gtk/release/dokushokai" "$A/penelope"; install -m755 "$L/haas/build/haas-gguf" "$A/"; install -m644 "$S/libonnxruntime.so" "$S/libsherpa-onnx-c-api.so" "$A/"; strip "$A/penelope" "$A/haas-gguf"
install -m644 "$P/vad.onnx" "$A/models/"; for m in sense parakeet parakeet3; do install -m644 "$P/$m/tokens.txt" "$A/models/$m/"; done; install -m644 "$P/e5/model.json" "$A/models/e5/"
cp -r "$ROOT/lib/mac/licenses" "$D/Licenses"; python3 "$ROOT/lib/mac/lic.py" x86_64-unknown-linux-gnu "$D/Licenses/Rust crates.txt" gtk >/dev/null
install -m644 "$ROOT/rs/dokusho/mihon/哲学の見本辞書.csv" "$L/はじめに.txt" "$L/Read me first.txt" "$D/"
ln -s ../lib/$N/penelope "$R/usr/bin/penelope"; install -m644 "$L/penelope.desktop" "$R/usr/share/applications/"; install -m644 "$ROOT/rs/src/web/favicon.svg" "$R/usr/share/icons/hicolor/scalable/apps/penelope.svg"
python3 -I - "$ROOT/rs/Penelope.ico" "$R/usr/share/icons/hicolor/256x256/apps/penelope.png" <<'PY'
import struct,sys
b=open(sys.argv[1],'rb').read()
for i in range(struct.unpack('<H',b[4:6])[0]):
    n,o=struct.unpack('<II',b[6+16*i+8:6+16*i+16])
    if b[6+16*i]==0: open(sys.argv[2],'wb').write(b[o:o+n]); break
PY
chmod -R u=rwX,go=rX "$R"; find "$R" -exec touch -h -d "@$SOURCE_DATE_EPOCH" {} +; KB=$(du -sk "$R" | cut -f1)
SHORT="Two-way live translation for conversations, running entirely on your computer"
# Arch、CachyOS、Manjaro、EndeavourOS
{ echo "pkgname = $N"; echo "pkgbase = $N"; echo "pkgver = $V-1"; echo "pkgdesc = $SHORT"; echo "url = $URL"; echo "builddate = $SOURCE_DATE_EPOCH"; echo "packager = illbouze"; echo "size = $((KB*1024))"; echo "arch = x86_64"; echo "license = custom"
  for d in glibc gcc-libs gtk3 webkit2gtk-4.1 alsa-lib curl xdg-utils hicolor-icon-theme; do echo "depend = $d"; done; echo "optdepend = noto-fonts-cjk: Japanese, Chinese and Korean subtitles"; } > "$R/.PKGINFO"
( cd "$R"; bsdtar --uid 0 --gid 0 --uname root --gname root -czf .MTREE --format=mtree --options='!all,use-set,type,uid,gid,mode,time,size,sha256,link' .PKGINFO usr; bsdtar --uid 0 --gid 0 --uname root --gname root -cf - .PKGINFO .MTREE usr | zstd -q -19 -T0 -f -o "$O/$N-$V-1-x86_64.pkg.tar.zst"; rm .PKGINFO .MTREE )
# Debian、Ubuntu、Linux Mint
cp -a "$R" "$T/deb"; mkdir "$T/deb/DEBIAN"; ( cd "$T/deb"; find usr -type f -print0 | sort -z | xargs -0 md5sum > DEBIAN/md5sums )
cat > "$T/deb/DEBIAN/control" <<C
Package: $N
Version: $V-1
Architecture: amd64
Maintainer: illbouze <78113484+illbouze1994@users.noreply.github.com>
Installed-Size: $KB
Depends: libc6 (>= 2.35), libstdc++6 (>= 11), libgcc-s1, libgtk-3-0 | libgtk-3-0t64, libwebkit2gtk-4.1-0 (>= 2.40), libasound2 | libasound2t64, curl, xdg-utils
Recommends: fonts-noto-cjk
Section: sound
Priority: optional
Homepage: $URL
Description: $SHORT
 Penelope shows what you say at once in the language each person reads.
 Speech recognition and translation run on this computer.
C
dpkg-deb -Zxz --root-owner-group --build "$T/deb" "$O/${N}_$V-1_amd64.deb" >/dev/null
# Fedora、openSUSE。必要な部品は、パッケージの名前ではなくライブラリの名前で書くので、どちらでも同じファイルが使える
cat > "$T/p.spec" <<C
%global debug_package %{nil}
%global __os_install_post %{nil}
%global _build_id_links none
%global __provides_exclude_from ^/usr/lib/$N/.*\$
%global __requires_exclude ^lib(sherpa-onnx|onnxruntime).*\$
Name: $N
Version: $V
Release: 1
Summary: $SHORT
License: Apache-2.0 AND MIT AND LicenseRef-Penelope-Licenses
URL: $URL
Requires: curl, xdg-utils, hicolor-icon-theme
Recommends: (google-noto-sans-cjk-fonts or google-noto-sans-cjk-vf-fonts or noto-sans-cjk-fonts)
%description
Penelope shows what you say at once in the language each person reads.
Speech recognition and translation run on this computer.
%install
cp -a $R/. %{buildroot}/
%files
/usr/bin/penelope
/usr/lib/$N
/usr/share/applications/penelope.desktop
/usr/share/icons/hicolor/scalable/apps/penelope.svg
/usr/share/icons/hicolor/256x256/apps/penelope.png
%doc /usr/share/doc/$N
C
rpmbuild -bb --quiet --target x86_64 --define "_topdir $T/rpm" --define "_binary_payload w19.zstdio" --define "_buildhost penelope" --define "use_source_date_epoch_as_buildtime 1" --define "clamp_mtime_to_source_date_epoch 1" "$T/p.spec"; cp "$T"/rpm/RPMS/x86_64/*.rpm "$O/"
# そのほか。展開したフォルダの中の penelope をそのまま開く
mkdir "$T/tar"; cp -a "$A" "$T/tar/Penelope"; cp -a "$D"/. "$T/tar/Penelope/"; tar -C "$T/tar" --sort=name --owner=0 --group=0 --numeric-owner -cf - Penelope | gzip -9n > "$O/$N-$V-linux-x86_64.tar.gz"
chmod 644 "$O"/*; ls -l "$O"
