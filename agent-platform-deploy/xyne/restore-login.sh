#!/bin/bash
# Restore a working xyne admin login after the checkout is re-cloned or re-pinned.
#
# Why this is a script and not a note: `pnpm run bootstrap:raw` is the only seeder, and it
# deliberately fails here because its compose file uses `build:` (impossible in a nested LXC).
# So the ACL/admin seeding has to be run by hand, and it needs three separate fixes applied
# first — otherwise the seed throws before it ever creates the admin user:
#
#   1. generate the Prisma client with 5.22.0, not the 6.19.3 that resolves first
#   2. patch apps/backend/scripts/seed.ts for this commit's schema (see patch_seed.py)
#   3. set a password (the seed never does) and approve a workspace join request
#
# Everything here is idempotent and additive. It never drops a volume and never deletes a user.
#
# Usage, from the Proxmox host:
#   pct exec 9101 -- docker run --rm --privileged --network xyne_default \
#     -v xyne_xyne-src:/app node:22-bookworm bash /app/restore-login.sh
set -uo pipefail

W=/app/apps/backend
VOL=/var/lib/docker/volumes/xyne_xyne-src/_data

export PATH=/app/node_modules/.bin:/app/apps/backend/node_modules/.bin:$PATH
export DATABASE_URL="postgresql://xyne:xyne123@postgres:5432/xyne_dev_db"
export COMMON_DATABASE_URL="postgresql://xyne:xyne123@postgres:5432/xyne_common?schema=common"

cd "$W" || { echo "FAIL: $W not found — is the xyne-src volume populated?"; exit 1; }

corepack enable >/dev/null 2>&1
corepack prepare pnpm@10.15.0 --activate >/dev/null 2>&1

echo "== 1. prisma generate (5.22.0, matching the @prisma/client this workspace resolves) =="
PRISMA=$(ls -d /app/node_modules/.pnpm/prisma@5.22.0/node_modules/prisma/build/index.js 2>/dev/null)
if [ -z "$PRISMA" ]; then
  echo "   prisma 5.22.0 not found in the store; run pnpm install first" >&2
  exit 1
fi
node "$PRISMA" generate --schema prisma/schema.prisma 2>&1 | grep -E "Generated|Error" | tail -2

echo "== 2. patch seed.ts for this commit's schema =="
if [ -f "$W/scripts/seed.ts" ]; then
  [ -f "$W/scripts/seed.ts.orig" ] || cp "$W/scripts/seed.ts" "$W/scripts/seed.ts.orig"
  # only the volume is visible inside the container, so look there first
  PATCHER=""
  for cand in /app/patch_seed.py /app/apps/backend/patch_seed.py /opt/xyne/patch_seed.py; do
    [ -f "$cand" ] && PATCHER="$cand" && break
  done
  if [ -n "$PATCHER" ]; then
    python3 "$PATCHER" "$W/scripts/seed.ts"
  else
    echo "   patch_seed.py not found in /app — seed will throw on UserGroup" >&2
  fi
else
  echo "   scripts/seed.ts missing; re-clone the repo first" >&2
  exit 1
fi

echo "== 3. seed (ACL + admin user) =="
# SLOW. On an already-seeded DB this takes 15+ minutes and sits at a plateau while the ACL
# seeding works through every resource -- that is not a hang. Run it detached and poll:
#   docker run -d --name xyne-restore --privileged --network xyne_default \
#     -v xyne_xyne-src:/app node:22-bookworm bash /app/restore-login.sh
#   docker logs xyne-restore --tail 20
# Progress shows up as rows landing: select count(*) from users;
pnpm exec dotenv -e .env.local -- pnpm exec tsx scripts/seed.ts 2>&1 \
  | grep -E "ACL system seeding|admin user|Failed to create" | tail -4

echo "== 4. set the admin password (hash lives on org_members) =="
pnpm exec tsx set-admin-password.ts admin@xyne.ai xynelocal@123 2>&1 | tail -2

echo "== 5. approve a workspace join request (email login gates on this) =="
pnpm exec tsx grant-admin-workspace.ts admin@xyne.ai 2>&1 | tail -2

echo
echo "Verify with:"
echo "  curl -sX POST -H 'Content-Type: application/json' \\"
echo "    -d '{\"email\":\"admin@xyne.ai\",\"password\":\"xynelocal@123\"}' \\"
echo "    http://10.0.64.20:3001/api/v2/auth/email/login     # expect 200"