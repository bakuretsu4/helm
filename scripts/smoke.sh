#!/bin/bash
# Click-through smoke test: runs the real window in the isolated virtual session, drives it with OMP_UI_SCRIPT
# (synthetic keys and mouse events) and checks the outcome on disk. Nothing touches your desktop or your config.
#
#   scripts/smoke.sh            # builds target/debug/omp-ui first
#
# Coordinates are window pixels at the default 1320x840 window and default config. A screenshot of the virtual
# screen shows the window offset by about (39, 40), so subtract that from positions read off a screenshot. If the
# layout changes on purpose, move them here.
set -u
cd "$(dirname "$0")/.."
cargo build -q 2>&1 | tail -3
fail=0
tmp=$(mktemp -d /tmp/omp-ui-smoke.XXXXXX)
trap 'rm -rf "$tmp"' EXIT

run() { # name, script text, wait seconds, env assignments...
  local name=$1 script=$2 wait=$3; shift 3
  printf '%s\n' "$script" > "$tmp/$name.txt"
  mkdir -p "$tmp/$name-cfg/omp-ui"
  [ -f "$tmp/$name.config" ] && cp "$tmp/$name.config" "$tmp/$name-cfg/omp-ui/config.json"
  env OMP_UI_NO_SESSION=1 OMP_UI_SCRIPT="$tmp/$name.txt" OMP_UI_TEST_CONFIG_HOME="$tmp/$name-cfg" \
      OMP_UI_LOGDIR="$tmp/$name-log" "$@" scripts/headless-shot.sh "$tmp/$name.png" "$wait" >/dev/null 2>&1
}
# Pixel-identical images (cmp would also see PNG metadata).
same() { [ "$(compare -metric AE "$1" "$2" null: 2>&1 | cut -d' ' -f1)" = 0 ]; }
check() { # name, description, condition (as shell test)
  if eval "$3"; then echo "ok    $1: $2"; else echo "FAIL  $1: $2"; fail=1; fi
}

# 1. Dragging the sidebar edge resizes it and saves the width.
run resize 'wait 1
drag 288 300 380 300
wait 1' 8
check resize "sidebar width saved after a drag" "grep -q '\"sidebar_width\": 380' '$tmp/resize-cfg/omp-ui/config.json'"

# 2. A category's Reset button restores only that category.
echo '{"accent":"#f87171","content_width":1000}' > "$tmp/reset.config"
run reset 'wait 2
click 1285 94
wait 1' 9 OMP_UI_SETTINGS=1
check reset "Theme reset restores the accent" "grep -q '\"accent\": \"#a78bfa\"' '$tmp/reset-cfg/omp-ui/config.json'"
check reset "Theme reset leaves Layout alone" "grep -q '\"content_width\": 1000' '$tmp/reset-cfg/omp-ui/config.json'"

# 3. Ctrl+N starts a second chat, and so a second omp process.
before=$(pgrep -f "omp --mode rpc-ui" | sort)
run newchat 'wait 4
key ctrl-n
wait 5' 14 &
sleep 12
during=$(pgrep -f "omp --mode rpc-ui" | sort)
wait
new=$(comm -13 <(echo "$before") <(echo "$during") | grep -c .)
check newchat "Ctrl+N starts another omp process (new: $new)" "[ $new -ge 2 ]"

# 4. Escape closes an open sheet. With a still backdrop the right-hand strip where the sheet sits must differ from
#    the same strip with the sheet open, and match the strip of a run that never opened it.
echo '{"backdrop":{"kind":"none"},"animations":false}' > "$tmp/esc_open.config"
cp "$tmp/esc_open.config" "$tmp/esc_closed.config"; cp "$tmp/esc_open.config" "$tmp/esc_never.config"
run esc_open 'wait 3' 6 OMP_UI_SETTINGS=1
run esc_closed 'wait 3
key escape
wait 1' 7 OMP_UI_SETTINGS=1
run esc_never 'wait 3' 6
strip() { magick "$1" -crop 420x600+880+80 +repage "$tmp/$2.strip.png"; }
strip "$tmp/esc_open.png" open; strip "$tmp/esc_closed.png" closed; strip "$tmp/esc_never.png" never
check esc "sheet visible before Escape" "! same $tmp/open.strip.png $tmp/never.strip.png"
check esc "strip matches a run without the sheet after Escape" "same $tmp/closed.strip.png $tmp/never.strip.png"

# 5. Alt+1 returns to the first chat. The first chat holds a draft; Ctrl+N opens an empty one on top.
cp "$tmp/esc_open.config" "$tmp/sw_a.config"; cp "$tmp/esc_open.config" "$tmp/sw_b.config"; cp "$tmp/esc_open.config" "$tmp/sw_c.config"
run sw_a 'wait 2
key ctrl-n
wait 2' 7 OMP_UI_DRAFT="a draft in the first chat"
run sw_b 'wait 2
key ctrl-n
wait 1
key alt-1
wait 2' 8 OMP_UI_DRAFT="a draft in the first chat"
run sw_c 'wait 3' 6 OMP_UI_DRAFT="a draft in the first chat"
composer() { magick "$1" -crop 700x50+470+775 +repage "$tmp/$2.composer.png"; }
composer "$tmp/sw_a.png" a; composer "$tmp/sw_b.png" b; composer "$tmp/sw_c.png" c
check switch "second chat shows an empty composer" "! same $tmp/a.composer.png $tmp/c.composer.png"
check switch "Alt+1 brings the first chat's draft back" "same $tmp/b.composer.png $tmp/c.composer.png"

# 5b. Shortcuts keep working after a dialog is closed with Escape: Ctrl+K, Escape, Ctrl+K must look like a single Ctrl+K.
cp "$tmp/esc_open.config" "$tmp/pal_once.config"; cp "$tmp/esc_open.config" "$tmp/pal_twice.config"
run pal_once 'wait 2
key ctrl-k
wait 1' 6
run pal_twice 'wait 2
key ctrl-k
wait 1
key escape
wait 1
key ctrl-k
wait 1' 8
magick "$tmp/pal_once.png" -crop 560x140+420+190 +repage "$tmp/once.pal.png"; magick "$tmp/pal_twice.png" -crop 560x140+420+190 +repage "$tmp/twice.pal.png"
check focus "palette reopens after being closed with Escape" "same $tmp/once.pal.png $tmp/twice.pal.png"

# 6. Window size and open chats come back. Seed a state file with a 1000x700 window and one saved chat; the chat
#    must show up (its title is in the header, so the picture differs from an unseeded run) and the next saved state
#    must still hold both.
mkdir -p "$tmp/restore-cfg/omp-ui"
printf '%s\n' '{"type":"session","id":"smoke-fx","cwd":"/tmp","title":"Restored chat"}' \
  '{"type":"message","id":"u1","parentId":null,"message":{"role":"user","content":"hello"}}' > "$tmp/restored.jsonl"
printf '{"width":1000,"height":700,"maximized":false,"chats":["%s"],"active":0}\n' "$tmp/restored.jsonl" > "$tmp/restore-cfg/omp-ui/state.json"
echo '{"backdrop":{"kind":"none"},"animations":false}' > "$tmp/restore-cfg/omp-ui/config.json"
env OMP_UI_NO_SESSION=1 OMP_UI_SCRIPT="$tmp/esc_open.txt" OMP_UI_TEST_CONFIG_HOME="$tmp/restore-cfg" OMP_UI_LOGDIR="$tmp/restore-log" \
  scripts/headless-shot.sh "$tmp/restore.png" 6 >/dev/null 2>&1
check restore "saved window size is saved again" "grep -q '\"width\": 1000' '$tmp/restore-cfg/omp-ui/state.json'"
check restore "saved chat is still listed" "grep -q 'restored.jsonl' '$tmp/restore-cfg/omp-ui/state.json'"
check restore "restored chat is shown (title in the header)" "magick '$tmp/restore.png' -crop 400x60+330+30 +repage '$tmp/restore.hdr.png'; magick '$tmp/sw_c.png' -crop 400x60+330+30 +repage '$tmp/plain.hdr.png'; ! same $tmp/restore.hdr.png $tmp/plain.hdr.png"

[ $fail = 0 ] && echo "all passed" || echo "some checks failed"
exit $fail
