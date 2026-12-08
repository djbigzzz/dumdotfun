#!/usr/bin/env bash
# Keeps the devnet demo alive until the end of judging.
#
#   bash run-helpers.sh                        # runs until 16 December 2026, 00:00 UTC
#   bash run-helpers.sh 2026-12-20T00:00:00Z   # another end
#   bash run-helpers.sh --stop                 # stops a running copy
#   bash run-helpers.sh --status               # says whether a copy is running
#
# It runs two things, both for Solana devnet only (the scripts refuse any other cluster):
#   - the crank: records results, marks and Raydium moves for everybody. It is started
#     again 30 seconds after it ever stops.
#   - the demo launcher: every 15 minutes it looks whether a new "Demo N" coin is due (one
#     every 4 hours) and claims the demo wallet's own settled bets.
# Their output goes to ../target/crank.log and ../target/demo-launcher.log.
# Only one copy runs at a time: a second start sees the lock folder and stops.
# On Windows it also asks the PC not to fall asleep from idleness while it runs. No setting is
# changed, and the request ends when the helpers stop. A closed lid or "Sleep" still sleeps it.
# After a restart of the PC the helpers are gone: start them again (start-helpers.cmd does it).
# HELPERS_DRY=1 runs both scripts as dry runs (nothing is sent), for trying this file out.
set -u
cd "$(dirname "$0")" || exit 1
mkdir -p ../target
LOCK=../target/helpers.lock
SEND="--send"
[ "${HELPERS_DRY:-}" = "1" ] && SEND=""

alive() { [ -f "$1" ] && kill -0 "$(cat "$1")" 2>/dev/null; }

case "${1:-}" in
  --status)
    if alive "$LOCK/pid"; then
      echo "running (process $(cat "$LOCK/pid")); keep-awake request: $(alive "$LOCK/awake.pid" && echo on || echo off)"
    else
      echo "not running"
    fi
    exit 0 ;;
  --stop)
    if alive "$LOCK/pid"; then
      touch "$LOCK/stop"
      for f in "$LOCK/crank.pid" "$LOCK/launcher.pid"; do alive "$f" && kill "$(cat "$f")" 2>/dev/null; done
      echo "asked the helpers to stop"
    else
      echo "the helpers are not running"
      rm -rf "$LOCK"
    fi
    exit 0 ;;
esac

END_TEXT="${1:-2026-12-16T00:00:00Z}"
END=$(date -u -d "$END_TEXT" +%s) || exit 1

if ! mkdir "$LOCK" 2>/dev/null; then
  if alive "$LOCK/pid"; then
    echo "the helpers are already running (process $(cat "$LOCK/pid"))"
    exit 0
  fi
  # A lock left behind by a copy that was killed, or by a restart of the PC.
  rm -rf "$LOCK"
  mkdir "$LOCK" || exit 1
fi
echo $$ > "$LOCK/pid"

stamp() { date -u +"%Y-%m-%dT%H:%M:%SZ"; }
running() { [ ! -f "$LOCK/stop" ] && [ "$(date -u +%s)" -lt "$END" ]; }
# Sleeps in short steps so that a stop is noticed within a few seconds.
nap() { local left=$1; while [ "$left" -gt 0 ] && running; do sleep 5; left=$((left - 5)); done; }

crank_loop() {
  while running; do
    echo "[$(stamp)] run-helpers: starting the crank" >> ../target/crank.log
    node --env-file-if-exists=.env crank.ts $SEND >> ../target/crank.log 2>&1 &
    echo $! > "$LOCK/crank.pid"
    wait $!
    echo "[$(stamp)] run-helpers: the crank stopped with code $?" >> ../target/crank.log
    nap 30
  done
}

launcher_loop() {
  while running; do
    echo "[$(stamp)] run-helpers: demo launcher run" >> ../target/demo-launcher.log
    node --env-file-if-exists=.env demo-launcher.ts $SEND >> ../target/demo-launcher.log 2>&1 &
    echo $! > "$LOCK/launcher.pid"
    wait $!
    nap 900
  done
}

# Asks Windows not to go to sleep from idleness, for as long as this script runs and the lock
# folder exists. It changes no setting. Where there is no PowerShell (not Windows) it does nothing.
keep_awake() {
  command -v powershell.exe >/dev/null 2>&1 || return 0
  [ -r "/proc/$$/winpid" ] || return 0
  HELPERS_LOCK_WIN="$(cygpath -aw "$LOCK")" HELPERS_WINPID="$(cat "/proc/$$/winpid")"     powershell.exe -NoProfile -NonInteractive -Command - >/dev/null 2>&1 <<'EOF' &
$power = Add-Type -Namespace DumHelpers -Name Power -PassThru -MemberDefinition '[DllImport("kernel32.dll")] public static extern uint SetThreadExecutionState(uint flags);'
[void]$power::SetThreadExecutionState([uint32]2147483649); while ((Test-Path -LiteralPath $env:HELPERS_LOCK_WIN) -and (Get-Process -Id $env:HELPERS_WINPID -ErrorAction SilentlyContinue)) { Start-Sleep -Seconds 20 }
EOF
  echo $! > "$LOCK/awake.pid"
}

echo "[$(stamp)] run-helpers: started, until $END_TEXT${SEND:+ (sending)}" >> ../target/crank.log
crank_loop &
CRANK_LOOP=$!
launcher_loop &
LAUNCHER_LOOP=$!
keep_awake
wait "$CRANK_LOOP" "$LAUNCHER_LOOP"
rm -rf "$LOCK"
echo "[$(stamp)] run-helpers: stopped" >> ../target/crank.log
