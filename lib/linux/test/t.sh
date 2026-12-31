#!/bin/bash
# 入れたパッケージの penelope を、仮の画面と仮のマイクで動かす。 t.sh 出力先 モデルのフォルダ
# 同じフォルダに、日本語の声 00.wav と英語の声 01.wav を置いておく（声は入れていない）。画面の操作も試すときは MORE=ui.sh。
# root 以外で動かす。要るもの: Xvfb pulseaudio(か pipewire-pulse) pactl paplay xdotool import(ImageMagick) dbus-run-session
O=$1; M=$2; H=$(dirname "$(readlink -f "$0")"); mkdir -p "$O"; exec > >(tee "$O/result.txt") 2>&1
if [ -z "$IN" ]; then export IN=1 HOME=$(mktemp -d) XDG_RUNTIME_DIR=$(mktemp -d); unset XDG_DATA_HOME WAYLAND_DISPLAY PULSE_SERVER; chmod 700 $XDG_RUNTIME_DIR; exec dbus-run-session -- bash "$0" "$@"; fi
. /etc/os-release; echo "== $PRETTY_NAME"; D=$HOME/.local/share/penelope; mkdir -p $D/data; export LANG=C.UTF-8
mkdir -p $D/models; [ -d "$M" ] && cp -rs "$(readlink -f "$M")"/. $D/models/
Xvfb :${N:-77} -screen 0 1400x900x24 >/dev/null 2>&1 & X=$!; export DISPLAY=:${N:-77}; sleep 1; openbox >/dev/null 2>&1 & export DISPLAY=:${N:-77}; sleep 1
pulseaudio -n --daemonize=no --exit-idle-time=-1 -L module-native-protocol-unix -L "module-null-sink sink_name=out sink_properties=device.description=PC_Speaker" -L "module-null-sink sink_name=voice rate=48000" -L "module-remap-source source_name=mic master=voice.monitor source_properties=device.description=Test_Mic format=s24le" >"$O/pulse.log" 2>&1 & PA=$!; sleep 2; pactl set-default-source mic; pactl set-default-sink out; pactl list short sources
shot() { import -window root "$O/$1.png"; }
if [ "$SETUP" = 1 ]; then penelope & sleep 6; shot setup; kill $!; wait $! 2>/dev/null; fi
echo '{"name":"Test","lang":"ja","v":1,"ui":"ja"}' > $D/data/settings.json
penelope & P=$!; T=$(date +%s)
for i in $(seq 900); do grep -q '部品の準備' $D/log.txt 2>/dev/null && break; kill -0 $P 2>/dev/null || { echo "起動せず終了"; break; }; sleep 1; done; echo "準備まで $(( $(date +%s)-T ))秒"; sleep 6
grep -h . $D/log.txt | tail -20; pactl list short source-outputs
paplay --device=voice "$H/00.wav"; sleep 5; paplay --device=voice "$H/01.wav"; sleep 6; shot talk
W=$(xdotool search --name '^Penelope$' | tail -1); wmctrl -lx
sleep 1; penelope; echo "2つ目の終わり方: $?"; sleep 1
tail -c 1500 $D/data/turns.jsonl 2>/dev/null
[ -n "$MORE" ] && . "$MORE"
wmctrl -c Penelope; sleep 4; kill -0 $P 2>/dev/null && echo "窓を閉じても残っている" || echo "閉じると終わった"; pgrep -a haas-gguf && echo "聞き取りが残っている"
find $D -maxdepth 3 -not -path '*webview*' -type f -not -path '*/models/*' | sed "s|$HOME|~|"; ls $D/data/xliff 2>/dev/null; echo '-- log'; cat $D/log.txt; kill $PA $X
