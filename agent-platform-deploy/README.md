# agent-bench — agno + xyne-spaces test bench

Alpine LXC on the Proxmox host `twnhost2` (`root@10.0.101.3`), VMID **9101**, on the
**twndev** segment `10.6.45.0/24` → actually **`10.0.64.20/24`**, gateway `10.0.64.1`,
bridge `twndev`. Docker runs **inside** the container; the Proxmox host has no Docker.

| | URL | notes |
|---|---|---|
| agno Agent UI | http://10.0.64.20:7777 | built from `agno-agi/agent-ui`; no published image exists |
| agno AgentOS API | http://10.0.64.20:7778 | agno 3.1.1 + Postgres(pgvector); chat needs `OPENAI_API_KEY` |
| xyne dashboard | http://10.0.64.20:5173 | `admin@xyne.ai` / `xynelocal@123` |
| xyne backend API | http://10.0.64.20:3001 | login: `POST /api/v2/auth/email/login` |
| xyne claw | http://10.0.64.20:3002 | |

## Operating it

```bash
export SSH_AUTH_SOCK=/run/user/1000/gcr/.ssh     # default agent socket on this box is EMPTY
ssh root@10.0.101.3

pct exec 9101 -- docker ps                        # status
pct exec 9101 -- sh -c 'cd /opt/agno && docker compose up -d'
pct exec 9101 -- sh -c 'cd /opt/xyne && docker compose up -d'
pct exec 9101 -- docker logs xyne-stack --tail 50 # NOT `docker exec` — see gotchas
```

Compose files live **inside** the container at `/opt/agno/docker-compose.yml` and
`/opt/xyne/docker-compose.yml`; the sources of truth are in `agno/` and `xyne/` here.

## Why it is built this way

Every one of these was a measured failure, not a preference:

- **The container had to be created `--unprivileged 0`.** `pct create` extracts the rootfs
  via `lxc-usernsexec` as uid 100000; with `--unprivileged 1` that uid cannot write the
  rootfs dir even at mode 777 (host-root is unmapped in the userns), so every create died
  with `tar: /var/lib/lxc/9101/rootfs: Cannot open: Permission denied`.
- **The image is Alpine's own `alpine-minirootfs`**, which `pct create` accepts as a URL.
  There is no Alpine template available on this host: `pveam list` is empty (no template
  repos configured), the local cache holds only `debian-13-standard`, every Alpine cloud
  qcow2 in the CDN index 404s on GET, and `download.proxmox.com/images/aplin/` is
  unreachable. minirootfs downloads fine.
- **Every container needs `privileged: true`.** `runc` in this nested LXC cannot apply
  capabilities: `unable to apply caps: operation not permitted`. `docker build` gives no
  way to request `--privileged`, so **nothing in a compose file may use `build:`** — xyne's
  own postgres service does, which is why infra is run as plain containers with
  `docker/init-db.sh` bind-mounted instead.
- **dockerd is managed by OpenRC** (`rc-service docker start`) and every service carries
  `restart: unless-stopped`, so a CT restart brings the whole bench back by itself.
- **`docker exec` does not work** (`runc` cannot create its process file under
  `/run/user/0`). Use `docker logs`.
- **`pct exec` wedged because the CT was at its memory ceiling** — measured 5220 MB against a
  6144 MB limit while the host's swap was 100% full (7/7 GB). `pct exec` returned nothing at
  all, which looks identical to a hang. Raised to 12288 MB (`pct set 9101 --memory 12288`);
  the host had 33 GB free. Now steady at ~5.6 GB with 5 consecutive clean `pct exec` probes.
  If `pct exec` ever returns nothing again, check `memory.current` in the CT's cgroup first.

## xyne upstream drift worked around

`scripts/seed.ts` does not run against its own schema at this commit. Fixes are in
`xyne/` and are applied to the checkout inside the volume:

| problem | fix |
|---|---|
| `db:seed` points at `prisma/seed.ts`, which does not exist | use `apps/backend/scripts/seed.ts` (via `tsx`; ESM) |
| client generated with prisma 6.19.3, runtime resolves `@prisma/client` 5.22.0 | generate with `prisma@5.22.0` |
| `userGroup.findUnique({where:{name}})` — schema exposes only `id`/`workspaceId_name` | `findFirst` |
| `UserGroup` requires a workspace; seed creates groups before the workspace exists | bootstrap org+workspace first; model is `Organization` (not `Org`) and needs `createdBy` |
| `Unknown argument userGroupId` — `User` has no such column | dropped; link via `UserGroupMapping`, which needs `user`/`userGroup` **relations** |
| seed never sets a password | `set-admin-password.ts` (scrypt, app's own `hashPassword`; hash lives on `org_members`) |
| login gates on an APPROVED `non_zero.workspace_join_requests` row | `grant-admin-workspace.ts` |

**To re-seed after a reset, run `xyne/restore-login.sh`** — it does the Prisma generate at the
right version, applies `patch_seed.py`, seeds, sets the password and approves the join request,
in that order. Run it detached: step 3 takes 15+ minutes on an already-seeded DB and plateaus
without being hung.

**`services:raw` is the only seeder** and is deliberately skipped — it regenerates a
compose file that uses `build:`. Run the seed by hand after any reset:

```bash
pct exec 9101 -- docker run --rm --privileged --network xyne_default \
  -v xyne_xyne-src:/app node:22-bookworm bash -c "bash /app/seed-dbg.sh > /app/seed.log 2>&1"
pct exec 9101 -- tail -30 /var/lib/docker/volumes/xyne_xyne-src/_data/seed.log
```

The backend's generated `.env.local` points at `localhost:5433`, which inside the stack
container is the container itself — `DATABASE_URL` and friends are overridden to
`postgres:5432` on the compose network.