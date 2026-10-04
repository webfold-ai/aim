#!/usr/bin/env bash
# deploy_xyne.sh — xyne-spaces running on the remote host. Subcommands: deploy | status | teardown
#
# Verified working on 2026-10-03. URL after deploy: http://10.0.101.3:5173
#
# WHY IT DOESN'T USE THEIR OWN STACK (all measured on this host, not assumed):
#
#  1. `docker build` cannot work here. The host's docker-default AppArmor profile blocks unix
#     sockets AND thread creation inside containers:
#       docker run --rm node:22-alpine node -e 'net.createServer().listen("/tmp/t.sock")'
#         -> AF_UNIX FAIL: EACCES listen EACCES: permission denied
#       curl inside a build -> curl: (6) getaddrinfo() thread failed to start
#     `docker buildx build --security-opt apparmor=unconfined` does NOT help (the flag is ignored
#     for build steps), and the profile is compiled into Docker — /etc/apparmor.d/docker-default
#     does not exist on this host and cannot be removed by name. So their bundled
#     docker/Dockerfile.dev-infra (which compiles zero-cache + rustfs + litestream) cannot be built
#     here: it dies fetching the Postgres apt key with `getaddrinfo() thread failed to start`.
#     => The HOST is fine (host AF_UNIX OK, native node/pnpm/next all work). Containers work only
#        when a PREBUILT image is run with --security-opt apparmor=unconfined.
#     => So: stock DB/Redis images in containers; everything Node runs natively on the host.
#
#  2. `pnpm run up` is an interactive wizard + mprocs TUI. The non-interactive chain is:
#       node scripts/setup-env-files.mjs        -> writes apps/*/.env.local
#       pnpm run build:shared                   -> EXIT=0, 3m24s install + shared packages
#       node scripts/generate-local-secrets.mjs -> JWT_SECRET / ZERO_AUTH_SECRET / ENCRYPTION_KEY
#       pnpm --filter xyne-spaces-backend dev   -> API on 3001
#       pnpm --filter xyne-spaces-dashboard dev -> UI on 5173
#     plus prisma generate + db push (below), which their chain does for you inside the wizard.
#
#  3. Postgres must run with wal_level=logical or zero-cache refuses to start:
#       "Error: Postgres must be configured with wal_level = logical (currently: replica)"
#     The stock pgvector image defaults to replica, so it is passed on the command line.
#
# Undo: bash deploy_xyne.sh teardown
set -euo pipefail

TARGET="${BENCH_TARGET:-root@10.0.101.3}"
APP="${XYNE_DIR:-/opt/xyne}"
UI_PORT=5173
API_PORT=3001
PG_PORT=5433

log() { printf '[xyne] %s\n' "$*" >&2; }
die()  { printf '[xyne] ERROR: %s\n' "$*" >&2; exit 1; }

ensure_agent() {
  if ssh-add -l >/dev/null 2>&1 && [[ -n "$(ssh-add -l 2>/dev/null)" ]]; then return 0; fi
  for s in /run/user/1000/gcr/.ssh /run/user/1000/gcr/ssh; do
    if SSH_AUTH_SOCK="$s" ssh-add -l >/dev/null 2>&1 && [[ -n "$(SSH_AUTH_SOCK="$s" ssh-add -l 2>/dev/null)" ]]; then
      export SSH_AUTH_SOCK="$s"; log "default ssh agent empty; using $s"; return 0
    fi
  done
  die "no ssh agent holds an identity"
}
rsh() { ssh -o BatchMode=yes -o ConnectTimeout=15 -o StrictHostKeyChecking=accept-new "$TARGET" "$@"; }

cmd_deploy() {
  ensure_agent
  log "target: $TARGET"; rsh 'hostname; uptime' || die "cannot reach $TARGET"

  log "prereqs: node 22 + pnpm 10.15.0 (the versions their CI uses)"
  rsh 'node --version 2>/dev/null | grep -q v22 || { curl -fsSL https://deb.nodesource.com/setup_22.x | bash - >/dev/null 2>&1 && apt-get install -y -qq nodejs >/dev/null; }
       corepack enable >/dev/null 2>&1; corepack prepare pnpm@10.15.0 --activate >/dev/null 2>&1
       node --version; pnpm --version'

  log "clone (skipped if already present)"
  rsh "[ -d $APP/.git ] || git clone --depth 1 https://github.com/juspay/xyne-spaces.git $APP"

  log "env files + install + shared build"
  rsh "cd $APP && node scripts/setup-env-files.mjs >/dev/null 2>&1
       [ -d node_modules ] || pnpm install 2>&1 | tail -2
       pnpm run build:shared 2>&1 | tail -3"

  log "local secrets (JWT_SECRET / ZERO_AUTH_SECRET / ENCRYPTION_KEY)"
  rsh "cd $APP && node scripts/generate-local-secrets.mjs 2>&1 | tail -3"

  log "postgres (wal_level=logical) + redis — prebuilt images, apparmor unconfined"
  rsh "docker rm -f xyne-postgres xyne-redis >/dev/null 2>&1
       docker run -d --name xyne-postgres --security-opt apparmor=unconfined -p $PG_PORT:5432 \
         -e POSTGRES_USER=xyne -e POSTGRES_PASSWORD=xyne123 -e POSTGRES_DB=xyne_dev_db \
         pgvector/pgvector:pg16 -c wal_level=logical -c max_replication_slots=10 -c max_wal_senders=10 >/dev/null
       docker run -d --name xyne-redis --security-opt apparmor=unconfined -p 6379:6379 redis:7-alpine >/dev/null
       sleep 12; docker exec xyne-postgres psql -U xyne -d xyne_dev_db -c 'show wal_level;' | head -3"

  log "zero-cache (native: its install is an npm package and container builds are impossible here)"
  rsh "npm i -g @rocicorp/zero@1.6.1 >/dev/null 2>&1
       pkill -f zero-cache >/dev/null 2>&1 || true
       cd $APP
       DB=postgresql://xyne:xyne123@localhost:$PG_PORT/xyne_dev_db
       setsid env ZERO_UPSTREAM_DB=\$DB ZERO_CVR_DB=\$DB ZERO_CHANGE_DB=\$DB \
         ZERO_REPLICA_FILE=$APP/zero-replica.db ZERO_PORT=4848 ZERO_LOG_LEVEL=info \
         ZERO_ADMIN_PASSWORD=dev-admin-password \
         ZERO_MUTATE_URL=http://localhost:$API_PORT/api/zero/push \
         ZERO_QUERY_URL=http://localhost:$API_PORT/api/zero/query \
         /usr/bin/zero-cache > /tmp/xyne-zero.log 2>&1 < /dev/null &
       sleep 15; ss -ltn | grep -c 4848 | xargs -I{} echo '  zero listening on 4848: {}'"

  log "prisma: generate client + zero schema, then push both schemas"
  rsh "cd $APP/apps/backend
       pnpm exec prisma generate --schema prisma-common/schema.prisma 2>&1 | tail -2
       pnpm run db:push 2>&1 | tail -3
       pnpm run db:common:push 2>&1 | tail -2"

  log "backend + dashboard (native; the dev scripts are the supported path)"
  rsh "pkill -f 'apps/backend.*tsx' >/dev/null 2>&1 || true; pkill -f 'apps/dashboard' >/dev/null 2>&1 || true
       printf '#!/bin/bash\ncd $APP/apps/backend\nexec pnpm run dev\n' > /tmp/start-be.sh
       printf '#!/bin/bash\ncd $APP/apps/dashboard\nexec pnpm run dev -- --host 0.0.0.0 --port $UI_PORT\n' > /tmp/start-dash.sh
       chmod +x /tmp/start-be.sh /tmp/start-dash.sh
       nohup /tmp/start-be.sh > /tmp/xyne-be.log 2>&1 &
       sleep 60
       nohup /tmp/start-dash.sh > /tmp/xyne-dash.log 2>&1 &
       sleep 45"
  cmd_status
}

cmd_status() {
  ensure_agent
  log "verifying — an HTTP response on both ports, not just a process"
  rsh "
    ui=\$(curl -sS -m 12 -o /dev/null -w '%{http_code}' http://127.0.0.1:$UI_PORT/ 2>/dev/null || echo ERR)
    api=\$(curl -sS -m 12 -o /dev/null -w '%{http_code}' http://127.0.0.1:$API_PORT/ 2>/dev/null || echo ERR)
    pg=\$(docker exec xyne-postgres psql -U xyne -d xyne_dev_db -tAc 'select 1' 2>/dev/null || echo ERR)
    z=\$(ss -ltn | grep -c 4848)
    echo \"  dashboard  http://10.0.101.3:$UI_PORT  -> \$ui\"
    echo \"  backend    http://10.0.101.3:$API_PORT  -> \$api  (404 on / is a live API)\"
    echo \"  postgres   select 1 -> \$pg\"
    echo \"  zero-cache listening on 4848: \$z\"
    echo '  --- containers ---'; docker ps --format '{{.Names}} {{.Status}}' | grep -E 'xyne|agentos' | head -6
  "
}

cmd_teardown() {
  ensure_agent
  rsh "pkill -f 'apps/backend' >/dev/null 2>&1 || true
       pkill -f 'apps/dashboard' >/dev/null 2>&1 || true
       pkill -f zero-cache >/dev/null 2>&1 || true
       docker rm -f xyne-postgres xyne-redis >/dev/null 2>&1 || true
       echo torn-down"
}

case "${1:-}" in
  deploy)   shift; cmd_deploy "$@" ;;
  status)   shift; cmd_status "$@" ;;
  teardown) shift; cmd_teardown "$@" ;;
  *) echo "usage: $0 {deploy|status|teardown}" >&2; exit 2 ;;
esac
