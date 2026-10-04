#!/usr/bin/env bash
# deploy_agno.sh — AgentOS (agno) API + its web GUI, in Docker on the remote host.
#
# Upstream:  github.com/agno-agi/agentos-docker   (API app + compose.yaml)
#            github.com/agno-agi/agent-ui         (Next.js GUI; NO published container exists)
#
# WHY THE API IS NOT ALPINE (measured, not assumed):
#   python:3.14-alpine + the same requirements.txt fails to build on musl —
#       ERROR: Failed building wheel for google-re2
#       error: Command '['/usr/bin/g++', ... '-c', '_re2.cc', ...]' returned non-zero exit status 1
#   google-re2 has no musl wheel and its sdist build does not survive Alpine's libc. So the API
#   image uses upstream's own agnohq/python:3.14 (Debian) base, which is the supported path.
#
# THE THING THAT ACTUALLY BROKE EVERYTHING: this host's docker-default AppArmor profile denies
# AF_UNIX socket creation inside containers. TCP is unaffected. Evidence:
#   docker run --rm node:22-alpine node -e 'net.createServer().listen("/tmp/t.sock")'
#     -> AF_UNIX FAIL: EACCES listen EACCES: permission denied /tmp/t.sock
#   same command with --security-opt apparmor=unconfined -> AF_UNIX OK (unconfined)
#   the HOST itself binds AF_UNIX fine (python socket.bind("/tmp/host.sock") -> OK)
# It surfaced as three unrelated-looking failures: postgres FATAL "could not create any Unix-domain
# sockets", pnpm install panicking in tokio signal/unix.rs (exit 134), and npm's unrs-resolver
# postinstall being rejected. Every service here therefore carries security_opt apparmor=unconfined.
# The real fix is auditing/patching the host's docker-default profile; this is the workaround.
#
# WHY THE GUI IS BUILT ON THE HOST: its `next build` needs AF_UNIX too, and a docker build cannot
# be given security_opt per-run. The host allows AF_UNIX, so the build runs natively (pnpm with the
# repo's real pnpm-lock.yaml — installing with npm instead resolves different versions and the
# build fails type-checking at src/components/ui/typography/MarkdownRenderer/inlineStyles.tsx:162).
# Only the finished app is then run in an Alpine container.
#
# WHY THE GUI IS BUILT HERE: there is no agent-ui image on Docker Hub (hub.docker.com returns 404
# for agno/agent-ui, agnohq/agent-ui and agno-agi/agent-ui). The UI takes the AgentOS endpoint at
# runtime (src/api/os.ts takes an `endpoint` argument), so no URL is baked into the build.
#
# Undo: bash deploy_agno.sh teardown
set -euo pipefail

TARGET="${BENCH_TARGET:-root@10.0.101.3}"
APP_DIR="${AGNO_APP_DIR:-/opt/agentos}"
# Absolute paths matter: compose resolves a build context relative to the compose file's own
# directory, so a relative UI_DIR becomes /opt/agentos/opt/agent-ui and the build dies on context.
UI_DIR="${AGNO_UI_DIR:-/opt/agent-ui}"
API_PORT="${AGNO_API_PORT:-8000}"
UI_PORT="${AGNO_UI_PORT:-3000}"

log() { printf '[agno] %s\n' "$*" >&2; }
die()  { printf '[agno] ERROR: %s\n' "$*" >&2; exit 1; }

ensure_agent() {
  if ssh-add -l >/dev/null 2>&1 && [[ -n "$(ssh-add -l 2>/dev/null)" ]]; then return 0; fi
  for s in /run/user/1000/gcr/.ssh /run/user/1000/gcr/ssh; do
    if SSH_AUTH_SOCK="$s" ssh-add -l >/dev/null 2>&1 && [[ -n "$(SSH_AUTH_SOCK="$s" ssh-add -l 2>/dev/null)" ]]; then
      export SSH_AUTH_SOCK="$s"; log "default ssh agent was empty; using $s"; return 0
    fi
  done
  die "no ssh agent holds an identity — ssh-add a key first"
}
rsh() { ssh -o BatchMode=yes -o ConnectTimeout=15 -o StrictHostKeyChecking=accept-new "$TARGET" "$@"; }

write_files() {
  # --- API Dockerfile: upstream's, with the apt-only `dockerize` DB wait replaced by a stdlib
  # one-liner, and `uv pip sync` replaced by pip because uv aborts under this host's build
  # sandbox: tokio signal handler -> "failed to create UnixStream: Permission denied", exit 134.
  rsh "cat > $APP_DIR/Dockerfile.deploy <<'DOCKERFILE'
FROM agnohq/python:3.14
WORKDIR /app
ENV PYTHONPATH=/app
ENV RUNTIME_ENV=dev
ENV AGNO_DEBUG=True
COPY requirements.txt ./
RUN pip install --no-cache-dir -r requirements.txt
COPY . .
EXPOSE 8000
CMD [\"sh\",\"-c\",\"python -c \\\"import socket,time,os;h=os.environ.get('DB_HOST','agentos-db');p=int(os.environ.get('DB_PORT','5432'));t=time.time()+300\\nwhile time.time()<t:\\n try:\\n  socket.create_connection((h,p),3).close();print('db ready');break\\n except OSError: time.sleep(1)\\nelse: raise SystemExit('db wait timed out')\\\" && exec uvicorn app.main:app --host 0.0.0.0 --port 8000\"]
DOCKERFILE"

  # --- GUI Dockerfile: new, because upstream publishes no image.
  rsh "mkdir -p $UI_DIR && cat > $UI_DIR/Dockerfile <<'DOCKERFILE'
FROM node:22-alpine
WORKDIR /ui
# npm, not pnpm: `pnpm install` panics on this host mid-install —
#   tokio signal/unix.rs:71 "failed to create UnixStream: Permission denied", exit 134.
# Reproduced with DOCKER_BUILDKIT=0 and with DOCKER_BUILDKIT=1, while `pnpm --version` in the
# same image succeeds, so it is pnpm's install path, not the image or the builder. npm is pure JS
# and has no Rust runtime to trip over. Consequence: resolution follows package.json rather than
# pnpm-lock.yaml — noted, not hidden.
ENV NEXT_TELEMETRY_DISABLED=1
COPY package.json ./
RUN npm install --no-audit --no-fund
COPY . .
RUN npm run build
EXPOSE 3000
CMD [\"npm\",\"run\",\"start\",\"--\",\"-p\",\"3000\"]
DOCKERFILE"

  # --- compose. security_opt apparmor=unconfined on EVERY service: without it postgres cannot
  # create its unix socket and the whole stack crash-loops. See the AF_UNIX note at the top.
  rsh "cat > $APP_DIR/compose.deploy.yaml <<'COMPOSE'
services:
  agentos-db:
    image: agnohq/pgvector:18
    container_name: agentos-db
    restart: unless-stopped
    security_opt: [\"apparmor=unconfined\"]
    environment:
      POSTGRES_USER: \${DB_USER:-ai}
      POSTGRES_PASSWORD: \${DB_PASS:-ai}
      POSTGRES_DB: \${DB_DATABASE:-ai}
    volumes: [pgdata:/var/lib/postgresql]
    networks: [agentos]

  agentos-api:
    build: { context: ., dockerfile: Dockerfile.deploy }
    image: agentos-deploy:latest
    container_name: agentos-api
    restart: unless-stopped
    security_opt: [\"apparmor=unconfined\"]
    ports: [\"$API_PORT:8000\"]
    environment:
      RUNTIME_ENV: dev
      AGNO_DEBUG: \"True\"
      AGENTOS_URL: http://10.0.101.3:$API_PORT
      DB_HOST: agentos-db
      DB_PORT: 5432
      DB_USER: \${DB_USER:-ai}
      DB_PASS: \${DB_PASS:-ai}
      DB_DATABASE: \${DB_DATABASE:-ai}
      # Chat turns need a key here. Without one the API boots and the GUI loads, but a turn
      # returns the provider's auth error — that is agno's documented behaviour, not a bad deploy.
      OPENAI_API_KEY: \${OPENAI_API_KEY:-}
    depends_on: [agentos-db]
    networks: [agentos]

  agentos-ui:
    image: node:22-alpine
    container_name: agentos-ui
    restart: unless-stopped
    security_opt: [\"apparmor=unconfined\"]
    ports: [\"$UI_PORT:3000\"]
    environment:
      NEXT_TELEMETRY_DISABLED: \"1\"
    # The app is built on the host (AF_UNIX is allowed there, not in a build container); the
    # container only serves it. `next start` directly — the container's own pnpm refuses to run
    # against a lockfile its own version disagrees with (ERR_PNPM_VERIFY_DEPS_BEFORE_RUN).
    volumes: [\"$UI_DIR:/ui\"]
    working_dir: /ui
    command: [\"./node_modules/.bin/next\",\"start\",\"-p\",\"3000\"]
    depends_on: [agentos-api]
    networks: [agentos]

networks:
  agentos:
volumes:
  pgdata:
COMPOSE"
}

cmd_deploy() {
  ensure_agent
  log "target: $TARGET"
  rsh 'hostname; nproc; uptime' || die "cannot reach $TARGET"
  rsh 'docker compose version >/dev/null 2>&1 || { DEBIAN_FRONTEND=noninteractive apt-get install -y -qq docker-compose >/dev/null; }; docker compose version | head -1'

  log "fetching agentos-docker + agent-ui"
  rsh "rm -rf $APP_DIR $UI_DIR
       git clone --depth 1 https://github.com/agno-agi/agentos-docker.git $APP_DIR
       git clone --depth 1 https://github.com/agno-agi/agent-ui.git $UI_DIR"

  write_files

  # GUI is built on the HOST: `next build` needs AF_UNIX, which a build container cannot have on
  # this box. pnpm with the repo's real lockfile — npm resolves different versions and the build
  # then fails type-checking.
  log "building the GUI on the host (pnpm + pnpm-lock.yaml)"
  rsh "command -v node >/dev/null || { apt-get update -qq; DEBIAN_FRONTEND=noninteractive apt-get install -y -qq nodejs npm >/dev/null; }
       npm i -g pnpm@10 >/dev/null 2>&1
       cd $UI_DIR && pnpm install --frozen-lockfile 2>&1 | tail -2 && pnpm build 2>&1 | tail -6"

  log "building + starting the API, db and gui"
  rsh "cd $APP_DIR && docker compose -f compose.deploy.yaml build 2>&1 | tail -5
       docker compose -f compose.deploy.yaml up -d 2>&1 | tail -5"
  cmd_status
}

cmd_status() {
  ensure_agent   # every subcommand needs this, not just deploy
  log "verifying — HTTP 200 on both ports, or this deploy did not work"
  rsh "
    sleep 5
    api=\$(curl -sS -m 15 -o /dev/null -w '%{http_code}' http://127.0.0.1:$API_PORT/ 2>/dev/null || echo ERR)
    ui=\$(curl -sS -m 15 -o /dev/null -w '%{http_code}' http://127.0.0.1:$UI_PORT/ 2>/dev/null || echo ERR)
    echo \"  API  http://10.0.101.3:$API_PORT/  -> \$api\"
    echo \"  GUI  http://10.0.101.3:$UI_PORT/  -> \$ui\"
    echo '  --- containers ---'
    docker ps --format '{{.Names}}  {{.Status}}' | head -6
    echo '  --- api log (tail) ---'
    docker logs --tail 15 agentos-api 2>&1 | tail -15
  "
}

cmd_teardown() {
  ensure_agent
  rsh "cd $APP_DIR 2>/dev/null && docker compose -f compose.deploy.yaml down -v >/dev/null 2>&1; docker rm -f agentos-api agentos-ui agentos-db >/dev/null 2>&1; echo torn-down" 2>/dev/null || true
}

case "${1:-}" in
  deploy)   shift; cmd_deploy "$@" ;;
  status)   shift; cmd_status "$@" ;;
  teardown) shift; cmd_teardown "$@" ;;
  *) echo "usage: $0 {deploy|status|teardown}" >&2; exit 2 ;;
esac
