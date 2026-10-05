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
| xyne claw | http://10.0.64.20:3002 |
| kaneo app | http://10.0.64.20:5273 |
| kaneo health | http://10.0.64.20:5273/api/health | |

## Operating it

**Check everything at once:** `./agent-platform-deploy/check-bench.sh` — container states,
memory, all four endpoints, and a real xyne login. Exit 0 means healthy.

```bash
export SSH_AUTH_SOCK=/run/user/1000/gcr/.ssh     # see the socket note below
ssh root@10.0.101.3

pct exec 9101 -- docker ps                        # status
pct exec 9101 -- sh -c 'cd /opt/agno && docker compose up -d'
pct exec 9101 -- sh -c 'cd /opt/xyne && docker compose up -d'
pct exec 9101 -- docker logs xyne-stack --tail 50 # NOT `docker exec` — see gotchas
```

Compose files live **inside** the container at `/opt/agno/docker-compose.yml` and
`/opt/xyne/docker-compose.yml`; the sources of truth are in `agno/` and `xyne/` here.

### The agent socket trap

This box has **two** SSH agent sockets and `SSH_AUTH_SOCK` may already point at the wrong one:

```
/run/user/1000/openssh_agent   <- often inherited; exists, but does NOT carry the Proxmox key
/run/user/1000/gcr/.ssh        <- carries it
```

Using the wrong one fails with a bare `Permission denied (publickey)`, which reads as a
permissions problem rather than a wrong-socket problem — the same shape of mistake as the
`pct create` failure. `check-bench.sh` therefore does **not** inherit `SSH_AUTH_SOCK`; it
defaults to the known-good socket and honours `BENCH_SSH_SOCK` as an override.

### Leftovers from the 2026-10-03 host install

The host cleanup removed `/opt/xyne` but **left the processes running** — a `pnpm run dev` ->
vite chain (5 pids) still holding a deleted cwd and **1078 MB** of host RAM. Found and stopped
2026-10-05.

It was bound to `127.0.0.1:5173` only, so it was never reachable on `10.0.101.x` — but that is
luck, not care: `--host 0.0.0.0` was in the original command line and only the bind address kept
it off the management VLAN. **Removing a directory is not removing a deployment.** After any
service deployment on the hypervisor, check for surviving processes:

```bash
ls -l /proc/*/cwd 2>/dev/null | grep deleted
ss -tlnp | grep -E ':5173|:3001'
```

Host swap is still fully consumed (7/7 GB) after the cleanup, which is the pressure that caused
the `pct exec` wedges documented above.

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

## Durability

The container is `onboot: 1` with `startup order=1,up=30`, so it returns by itself after a
**Proxmox host reboot** as well as a container one. Verified with an actual `pct reboot 9101`:
dockerd came up under OpenRC, all seven containers were back within 3 minutes, and agno UI,
agno API, xyne dashboard and the xyne login all answered 200. xyne sessions survive the reboot
because `JWT_SECRET` is persisted in the generated `.env.local` inside the volume.

The **host** has deliberately not been rebooted and should not be by an agent — it carries 96
days of uptime and 24 other guests. The `onboot` flag is what removes the need for that test.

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
## kaneo — deployed

Deployed 2026-10-05 on **port 5273** (xyne's dashboard already owns 5173). No seeded account:
sign up at the URL. `KANEO_CLIENT_URL` is set to the bench address — upstream ships
`localhost:5173`, which would make the browser call the user's own machine and lose CORS and
first-party cookies.

It was the easy one: upstream ships a **published image** (`ghcr.io/usekaneo/kaneo:latest`), so
unlike xyne there is nothing to build and none of the seed patching applies.

**Verified by negative control**, not just asserted: with `docker stop kaneo-app` both kaneo
probes fall to `000` / curl exit 7, and they return to 200 when it is restarted. The check is
not vacuously passing.

Do not confuse it with `nexus`: `planning/unified-platform/kaneo-web-recipe.md` documents kaneo's
web API being *reimplemented in Rust* against nexus, and its Risk 1 is a genuine blocker — that
port creates no `Workspace` row at sign-up, so every project/task route answers 403. That is a
problem with the Rust reimplementation, **not** with upstream kaneo, which is what is deployed
here.

## kaneo — history (staged, not deployed)

`kaneo/` originally held a ready-to-run stack. Clay scoped this bench to "both" platforms
(agno + xyne), so it was prepared rather than deployed, and it was not running at that point.

kaneo is the easiest of the three: upstream ships `compose.yml` with a **published image**
(`ghcr.io/usekaneo/kaneo:latest`), so unlike xyne there is nothing to build and none of the
seed patching applies. The image pull is verified.

```bash
pct exec 9101 -- sh -c 'cd /opt/kaneo && docker compose up -d'   # -> http://10.0.64.20:5273
```

Staged at `/opt/kaneo/` (compose + a generated `.env` with a real `AUTH_SECRET`, mode 600).
Port **5273**, because xyne's dashboard owns 5173.

Two things to know before running it:

- **There is no seeded account.** Sign-up is the only way in, and `KANEO_CLIENT_URL` must be the
  bench address or the browser will call `localhost` and lose CORS and first-party cookies.
- **Do not confuse it with `nexus`.** `planning/unified-platform/kaneo-web-recipe.md` documents
  kaneo's web API being *reimplemented in Rust* against `nexus`, and its Risk 1 is a genuine
  blocker — that port creates no `Workspace` row at sign-up, so every project/task route answers
  403. That is a problem with the Rust reimplementation, **not** with upstream kaneo, which is
  what this compose deploys.
