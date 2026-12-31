xdotool windowactivate --sync $W; c() { xdotool mousemove $1 $2; sleep .2; xdotool click 1; sleep ${3:-2}; }
printf 'Hannah Arendt wrote The Life of the Mind.\nThinking is not the same as knowing.\n' > /tmp/note.txt
c 348 78; shot window; c 133 216 6; wmctrl -l; shot over; paplay --device=voice "$H/00.wav" & sleep 13; shot over2; sleep 7; wmctrl -c "Penelope Subtitles"; sleep 1
c 182 78 3; shot books; c 300 230 3; shot chooser; xdotool key ctrl+l; sleep .5; xdotool type --delay 30 /tmp/note.txt; sleep .5; xdotool key Return; sleep 6; shot added
c 418 78 4; shot setup2; c 482 78; shot help; c 268 78 3; shot connect; c 104 78; c 150 790 3; shot record
