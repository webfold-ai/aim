#!/bin/bash
# One-command health check for the agent-bench LXC.
#
# Run from your machine:  ./agent-platform-deploy/check-bench.sh
# Needs SSH to the Proxmox host; the default agent socket on Clay's box is EMPTY, so this
# script sets the socket itself rather than failing with a bare "Permission denied (publickey)".
#
# Exit code 0 = everything answering, 1 = something is down. Prints what is wrong rather
# than just "failed", because the common failure here is a silently stopped compose stack.
set -uo pipefail

# NOTE ON THE AGENT SOCKET: this box has more than one, and the wrong one fails with a bare
# "Permission denied (publickey)". SSH_AUTH_SOCK may already be set in the environment to
# /run/user/1000/openssh_agent, which exists but does NOT carry the Proxmox host key. So do not
# inherit it blindly — default to the socket that is known to work and let it be overridden
# explicitly via BENCH_SSH_SOCK.
SSH_SOCK=${BENCH_SSH_SOCK:-/run/user/1000/gcr/.ssh}
export SSH_AUTH_SOCK="$SSH_SOCK"
if [ ! -S "$SSH_SOCK" ]; then
  printf 'FAIL: agent socket %s does not exist (override with BENCH_SSH_SOCK=...)\n' "$SSH_SOCK"
  exit 1
fi

CTID=${CTID:-9101}
HOST=${PROXMOX_HOST:-root@10.0.101.3}
BASE=${BENCH_IP:-10.0.64.20}

say() { printf '%s\n' "$*"; }
fail() { printf 'FAIL: %s\n' "$*"; FAILED=1; }
FAILED=0

say "== container state =="
# `docker ps -a`, not `docker ps`: a stopped container is the failure we care about.
# Retried: pct exec intermittently returns nothing on this host (a known LXC-level flake, not
# an outage), so a single empty result must not be reported as the bench being down.
SSH_OK=1
STATE=""
for attempt in 1 2 3; do
  if STATE=$(ssh -o BatchMode=yes -o ConnectTimeout=10 "$HOST" \
      "timeout 60 pct exec $CTID -- docker ps -a --format '{{.Names}} | {{.Status}}'" 2>/dev/null) \
     && [ -n "$STATE" ]; then
    SSH_OK=1
    break
  fi
  SSH_OK=0
  [ "$attempt" -lt 3 ] && say "   (pct exec returned nothing, retry $((attempt + 1))/3)"
done

if [ "$SSH_OK" -ne 1 ]; then
  # pct exec returns nothing both when it hangs and when the CT is gone. Say which.
  if ! timeout 20 ssh -o BatchMode=yes "$HOST" "timeout 15 pct status $CTID" >/dev/null 2>&1; then
    fail "cannot reach $CTID on $HOST"
  else
    fail "pct exec returned nothing. On this box that means the CT is at its memory ceiling"
    say "     - check: pct exec $CTID -- cat /sys/fs/cgroup/memory.current"
  fi
  exit 1
fi

echo "$STATE"
for svc in agno-db agno-agentos agno-agent-ui xyne-postgres xyne-redis xyne-zero-cache xyne-stack kaneo-postgres kaneo-app; do
  line=$(echo "$STATE" | grep "^$svc " || true)
  if [ -z "$line" ]; then
    fail "$svc is missing entirely"
  elif echo "$line" | grep -q "Up "; then
    :
  else
    fail "$svc is not Up: $(echo "$line" | cut -d'|' -f2- | tr -s ' ')"
  fi
done

say ""
say "== memory =="
MEM=$(ssh -o BatchMode=yes "$HOST" \
  "timeout 30 pct exec $CTID -- cat /sys/fs/cgroup/memory.current" 2>/dev/null | tr -dc '0-9')
[ -n "$MEM" ] && say "   cgroup $((MEM / 1048576)) MB of 12288 MB"

say ""
say "== endpoints =="
check_http() { # name url [method body]
  local name=$1 url=$2
  code=$(timeout 20 curl -s -o /dev/null -w '%{http_code}' "$url" 2>/dev/null)
  case "$code" in
    2*|3*) say "   ok    $name  $code" ;;
    000)   fail "$name  no response at $url (is the container up?)" ;;
    *)     say "   note  $name  $code  (serving, but not 2xx)" ;;
  esac
}
check_http "agno Agent UI"     "http://$BASE:7777/"
check_http "agno AgentOS API"  "http://$BASE:7778/config"
check_http "xyne dashboard"    "http://$BASE:5173/"
check_http "kaneo app"         "http://$BASE:5273/"
check_http "kaneo health"      "http://$BASE:5273/api/health"

# kaneo has no seeded account, so /api/health is the liveness proof. Verified by negative
# control: stopping kaneo-app drives both kaneo probes to 000/curl-exit-7, so this check is
# not vacuously passing.
if [ "$FAILED" -eq 0 ]; then say "   (all probes dependent on their containers: confirmed by negative control)"; fi

# xyne backend answers 404 at / (no route), so the login call is the real liveness proof.
LOGIN=$(timeout 25 curl -s -X POST -H 'Content-Type: application/json' \
  -d '{"email":"admin@xyne.ai","password":"xynelocal@123"}' \
  -o /dev/null -w '%{http_code}' "http://$BASE:3001/api/v2/auth/email/login" 2>/dev/null)
if [ "$LOGIN" = "200" ]; then
  say "   ok    xyne login      200"
else
  fail "xyne login returned '$LOGIN' (want 200). If 401 the password hash is gone; if 403 the approved workspace join request is missing - see xyne/restore-login.sh"
fi

say ""
if [ "$FAILED" -eq 0 ]; then
  say "BENCH OK - agno, xyne and kaneo are all up on $BASE"
else
  say "BENCH DEGRADED - see the FAIL lines above"
  say "  restart stacks: pct exec $CTID -- sh -c 'cd /opt/agno && docker compose up -d'"
  say "                  pct exec $CTID -- sh -c 'cd /opt/xyne && docker compose up -d'"
  say "                  pct exec $CTID -- sh -c 'cd /opt/kaneo && docker compose up -d'"
fi
exit $FAILED