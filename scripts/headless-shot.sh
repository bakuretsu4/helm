#!/bin/bash
# Runs omp-ui in an isolated virtual KWin session (own D-Bus, own Wayland socket), waits, and
# saves a screenshot. Nothing touches your real desktop or your real omp-ui config.
#
#   scripts/headless-shot.sh OUT.png [WAIT_SECONDS=8] [WIDTHxHEIGHT=1400x900] [BINARY=target/debug/omp-ui]
#
# Environment passes through, e.g. OMP_UI_PROMPT, OMP_UI_OPEN, OMP_UI_SETTINGS. XDG_CONFIG_HOME is
# forced to a throwaway directory unless you set OMP_UI_TEST_CONFIG_HOME.
set -u
OUT=$(realpath -m "$1"); WAIT=${2:-8}; SIZE=${3:-1400x900}; BIN=${4:-$(dirname "$0")/../target/debug/omp-ui}
BIN=$(realpath "$BIN")
export OUT WAIT BIN W=${SIZE%x*} H=${SIZE#*x}
export XDG_CONFIG_HOME=${OMP_UI_TEST_CONFIG_HOME:-$(mktemp -d /tmp/omp-ui-shot-cfg.XXXXXX)}
LOGDIR=${OMP_UI_LOGDIR:-$(mktemp -d /tmp/omp-ui-shot-log.XXXXXX)}; mkdir -p "$LOGDIR"; export LOGDIR
timeout 240 dbus-run-session -- bash -c '
  # Kill only processes that belong to this private bus. Never match by name: the real session
  # runs the same daemons (xdg-desktop-portal, ksecretd) and they must not be touched.
  cleanup() {
    for p in /proc/[0-9]*; do
      [ -r "$p/environ" ] || continue
      pid=${p#/proc/}; [ "$pid" = "$$" ] && continue
      if tr "\0" "\n" < "$p/environ" 2>/dev/null | grep -qxF "DBUS_SESSION_BUS_ADDRESS=$DBUS_SESSION_BUS_ADDRESS"; then
        kill "$pid" 2>/dev/null
      fi
    done
  }
  trap cleanup EXIT
  SOCK=omp-shot-$$
  kwin_wayland --virtual --socket $SOCK --width $W --height $H --no-lockscreen --no-global-shortcuts >"$LOGDIR/kwin.log" 2>&1 &
  sleep 3
  export WAYLAND_DISPLAY=$SOCK XDG_SESSION_TYPE=wayland
  unset DISPLAY
  "$BIN" >"$LOGDIR/app.log" 2>&1 &
  sleep "$WAIT"
  spectacle -b -n -f -o "$OUT" >"$LOGDIR/spectacle.log" 2>&1
  sleep 1
' >"$LOGDIR/session.log" 2>&1
echo "screenshot: $OUT   logs: $LOGDIR   config: $XDG_CONFIG_HOME"
