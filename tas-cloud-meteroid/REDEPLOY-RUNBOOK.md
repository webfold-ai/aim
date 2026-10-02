# Meteroid redeploy runbook — fresh host (mini1 retirement path)

**2026-09-30.** mini1 (10.7.47.106) is offline; this runbook deploys Meteroid onto any fresh
Debian-12 host on the tenant mesh (10.7.47.0/24) — whether mini1 returns or a replacement node
takes its address. Everything here was verified against the same compose shape on the dev box
(stack brought up healthy, then torn down) before being written.

## 0. Preconditions (the new host)

- Debian 12, reachable over SSH as `sysadmin` (the house ansible user)
- NetBird enrolled, inside `10.7.47.0/24` (`private_cidr` in the inventory)
- Docker Engine + compose v2 (`docker info` green)
- DNS: `meteroid.ptyktos.com` re-pointed at the new host (or the cloudflared tunnel re-routed —
  cloudflared config lives with the tunnel owner; the ptyktos SaaS relay does NOT front Meteroid)
- Secrets ready (§3) — none may live in this repo

## 1. Inventory override (do not edit the committed inventory in place)

```bash
cd ~/projects/tas-cloud-meteroid/ansible
cat > inventory.ini << 'EOF'
[meteroid]
tc-ptyktos-meteroid-api ansible_host=<NEW_HOST_IP>

[sidecar]
tc-ptyktos-meteroid-sidecar ansible_host=<NEW_HOST_IP>

[all:vars]
tenant_name=ptyktos
private_cidr=10.7.47.0/24
meteroid_public_domain=meteroid.ptyktos.com
meteroid_admin_email=admin@ptyktos.com
meteroid_app_host=<NEW_HOST_IP>
sidecar_host=<NEW_HOST_IP>
dialkey=tc_ptyktos_meteroid_dialkey_001
EOF
ansible-playbook -i inventory.ini site.yml --syntax-check   # must pass before any run
ansible-playbook -i inventory.ini site.yml
```

Known-good shape: the compose template fixes are already in the local checkout
(clickhouse `depends_on` indentation; `meteroid-db` bound to `127.0.0.1:5436:5432` — the host
port conflict that bit the dev-box bring-up). If the compose template drifts upstream, the
same two fixes re-apply.

## 2. Bring-up verification (in order)

```bash
docker compose -f <meteroid_project_dir>/docker-compose.yml ps   # all healthy
curl -s http://127.0.0.1:8084/health    # -> OK   (REST, the ptyktos-api contract)
curl -s http://127.0.0.1:3000/ -o /dev/null -w '%{http_code}\n'   # console loads
```

## 3. Secrets (exactly what is needed, where each lives)

| Secret | Set where | Notes |
|---|---|---|
| `JWT_SECRET` | compose `.env` on the host (0600) | `openssl rand -hex 24` |
| `INTERNAL_API_SECRET` | compose `.env` | `openssl rand -hex 24` |
| `SECRETS_CRYPT_KEY` | compose `.env` | exactly 32 chars |
| `DATABASE_PASSWORD` | compose `.env` | matches the rendered compose |
| Meteroid **API key** (for ptyktos-api) | minted post-bootstrap (§4), stored in kleis + ptyktos-api env `METEROID_API_KEY` | never in this repo |

## 4. Bootstrap + key mint (fresh instance)

1. Console at `http://<host>:3000` → create the org (`ptyktos`), admin user
   `admin@ptyktos.com`. Mailer is not configured — use the console directly (no magic-link
   dependency on a fresh instance).
2. Console → API keys → mint the key ptyktos-api will use.
3. Verify with the real contract before touching ptyktos-api env:
   `curl -s -H "Authorization: Bearer <key>" http://<host>:8084/api/v1/customers` → 200.

## 5. Data restore (ONLY if mini1 comes back with its volume)

```bash
# on mini1 (if revived):
docker exec meteroid-deploy-meteroid-db-1 pg_dump -U meteroid meteroid > meteroid-$(date -u +%F).sql
# on the new host:
docker exec -i meteroid-deploy-meteroid-db-1 psql -U meteroid meteroid < meteroid-<date>.sql
```
No dump exists for a fresh start — skip to §4. **Customers re-onboard instead of restoring** if
mini1's disk is unrecoverable: the ledger (Formance) holds the wallet balances, not Meteroid —
billing state is NOT lost with the Meteroid instance (that separation is why the wallet lives
in Formance).

## 6. Wire ptyktos-api (the end-to-end gate)

```bash
# on the api node:
export METEROID_URL=http://<NEW_HOST_IP>:8084
export METEROID_API_KEY=<key from §4>
```
Then verify: `curl -s http://127.0.0.1:8080/health` → `"billing":true` stays true, and issue one
usage event through any billable endpoint → confirm it appears in Meteroid
(console → usage, or `GET /api/v1/events` style probe). Until this step passes,
`docs/PLATFORM-PLANE.md` usage-ingest stays BLOCKED on this line item.
