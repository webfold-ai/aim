#!/bin/bash
# Create the xyne admin user.
#
# `services:raw` normally seeds the DB, but that phase is skipped here (its compose file
# wants to build images, which cannot work in this nested LXC), so the users table ends up
# empty and every login fails.
#
# The repo's `db:seed` script is stale - it points at prisma/seed.ts, which does not exist;
# the real file is apps/backend/scripts/seed.ts. It is ESM, so ts-node's default CommonJS
# resolution fails with ERR_MODULE_NOT_FOUND; tsx is the runner that works. Env comes from
# apps/backend/.env.local via dotenv, since src/config/env.ts hard-requires JWT_SECRET.
set -uo pipefail
cd "$(dirname "$0")/../../apps/backend" 2>/dev/null || cd /app/apps/backend

corepack enable >/dev/null 2>&1
corepack prepare pnpm@10.15.0 --activate >/dev/null 2>&1

export DATABASE_URL="${DATABASE_URL:-postgresql://xyne:xyne123@postgres:5432/xyne_dev_db}"
export COMMON_DATABASE_URL="${COMMON_DATABASE_URL:-postgresql://xyne:xyne123@postgres:5432/xyne_common?schema=common}"

pnpm exec dotenv -e .env.local -- pnpm exec tsx scripts/seed.ts