#!/usr/bin/env bash
# Safely update the GlassDeck agent on this machine (systemd user service).
#
#   agent/packaging/deploy.sh            build from this checkout, install, restart, verify
#   agent/packaging/deploy.sh --rollback put the previous binary back and restart
#   agent/packaging/deploy.sh --check    only run the health check
#
# The agent is the main control centre, so an update must never leave it down:
# the old binary is kept as glassdeck.prev, and if the new one isn't healthy
# within the check window it's put back automatically. One deploy at a time.
set -euo pipefail

BIN_DIR="${GLASSDECK_BIN_DIR:-$HOME/.local/bin}"
BIN="$BIN_DIR/glassdeck"
PREV="$BIN.prev"
UNIT="${GLASSDECK_UNIT:-glassdeck}"
PORT="${GLASSDECK_PORT:-8788}"
SETTLE="${GLASSDECK_SETTLE_S:-10}"   # must stay up this long after "ready"
READY_WAIT="${GLASSDECK_READY_S:-30}"
STATE_DIR="${XDG_STATE_HOME:-$HOME/.local/state}/glassdeck"
LOG="$STATE_DIR/deploy.log"
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
AGENT_DIR="$(dirname "$HERE")"

mkdir -p "$STATE_DIR"
exec 9>"$STATE_DIR/deploy.lock"
flock -n 9 || { echo "Another deploy is running." >&2; exit 1; }

log() { printf '%s %s\n' "$(date -Is)" "$*" | tee -a "$LOG"; }

# Healthy = unit active, logged "agent ready" since $1, port listening,
# `glassdeck status` answers, and it stays active for $SETTLE seconds.
healthy() {
  local since="$1" i
  for ((i = 0; i < READY_WAIT; i++)); do
    # not `| grep -q`: with pipefail, grep quitting early fails the pipeline
    if [[ "$(journalctl --user -u "$UNIT" --since "$since" --no-pager -q 2>/dev/null)" == *"agent ready"* ]]; then
      break
    fi
    sleep 1
  done
  ((i < READY_WAIT)) || { log "health: no 'agent ready' within ${READY_WAIT}s"; return 1; }
  for ((i = 0; i < 5; i++)); do
    [[ -n "$(ss -Hltn "sport = :$PORT")" ]] && break
    sleep 1
  done
  ((i < 5)) || { log "health: nothing listening on :$PORT"; return 1; }
  "$BIN" status >/dev/null 2>&1 || { log "health: 'glassdeck status' failed"; return 1; }
  sleep "$SETTLE"
  systemctl --user is-active -q "$UNIT" || { log "health: unit not active after ${SETTLE}s"; return 1; }
  local restarts
  restarts=$(systemctl --user show "$UNIT" -p NRestarts --value)
  [[ "${restarts:-0}" == "${BASE_RESTARTS:-0}" ]] || { log "health: unit restarted itself ($restarts)"; return 1; }
  return 0
}

restart_and_check() {
  local since
  since="@$(date +%s)"
  sleep 1 # journal --since has 1 s resolution
  systemctl --user restart "$UNIT"
  BASE_RESTARTS=$(systemctl --user show "$UNIT" -p NRestarts --value)
  healthy "$since"
}

case "${1:-}" in
  --check)
    BASE_RESTARTS=$(systemctl --user show "$UNIT" -p NRestarts --value)
    healthy "@$(date -d "$(systemctl --user show "$UNIT" -p ActiveEnterTimestamp --value)" +%s)" && echo "healthy"
    exit ;;
  --rollback)
    [[ -x "$PREV" ]] || { echo "No previous binary at $PREV." >&2; exit 1; }
    cp -f "$BIN" "$BIN.bad" 2>/dev/null || true
    install -m755 "$PREV" "$BIN.new" && mv -f "$BIN.new" "$BIN"
    log "rollback: restored $PREV"
    restart_and_check && log "rollback: healthy" || { log "rollback: NOT healthy"; exit 1; }
    exit ;;
  "") ;;
  *) echo "usage: $0 [--check|--rollback]" >&2; exit 2 ;;
esac

commit="$(git -C "$AGENT_DIR" rev-parse --short HEAD 2>/dev/null || echo unknown)"
dirty=""
git -C "$AGENT_DIR" diff --quiet HEAD -- . 2>/dev/null || dirty="+dirty"
log "deploy: building $commit$dirty"
if [[ -n "${GLASSDECK_NEW_BIN:-}" ]]; then # tests: install this file instead of building
  new="$GLASSDECK_NEW_BIN"
else
  cargo build --release --locked -p glassdeckd --manifest-path "$AGENT_DIR/Cargo.toml"
  new="$AGENT_DIR/target/release/glassdeck"
fi
"$new" --help >/dev/null # refuses to install a binary that won't even start

[[ -x "$BIN" ]] && cp -f "$BIN" "$PREV"
install -m755 "$new" "$BIN.new" && mv -f "$BIN.new" "$BIN" # atomic swap
log "deploy: installed $commit$dirty, restarting $UNIT"

if restart_and_check; then
  log "deploy: $commit$dirty healthy"
else
  log "deploy: $commit$dirty unhealthy, rolling back"
  if [[ -x "$PREV" ]]; then
    cp -f "$BIN" "$BIN.bad"
    install -m755 "$PREV" "$BIN.new" && mv -f "$BIN.new" "$BIN"
    restart_and_check && log "deploy: rolled back, healthy" || log "deploy: rollback NOT healthy, check journalctl --user -u $UNIT"
  fi
  exit 1
fi
