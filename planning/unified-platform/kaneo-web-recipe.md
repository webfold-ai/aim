# kaneo-web-recipe — running the unmodified kaneo web app against nexus

Date 2026-10-03. Upstream kaneo read at **`/var/tmp/unified-platform/kaneo`, shallow clone `a76f70a`**
("feat(web): wire the task copy shortcuts (#1897)"), **licence MIT** (`LICENSE:1-3`, "Copyright (c)
2024 Andrej Acevski"). `git status --short` there: clean; I never wrote to it. nexus read at
`~/orca/workspaces/opsfold/nexus-foundation` and `…/nexus-kaneo-facade` (`git status --short`: only
`.harness/*`, the harness's own files — untouched). `~/projects/opsfold` was read once for
`git status --short` (4 modified files, all pre-existing) and not written to.

Everything below is read-only analysis plus two new files. **I ran no install, no build and no test
suite, and I make no claim that anything passes.**

---

## What I extracted and how

Deliverables:

* `docs/kaneo-web.md` — build recipe, env vars, nexus serving, the type-contract answer, the manual
  browser checklist, the S1 route set, owner questions.
* `scripts/kaneo-smoke.sh` — bash+curl S1 walk. `bash -n` clean. **NOT RUN** (nexus is not built).

Method: read `apps/web/package.json`, `apps/web/vite.config.ts`, `apps/web/tsconfig*.json`,
`packages/libs/{package.json,src/hono.ts,src/api-url.ts}`, `apps/web/Dockerfile`,
`apps/web/nginx.kaneo.conf`, `pnpm-workspace.yaml`, `pnpm-lock.yaml`, `packages/permissions/package.json`;
kaneo call sites under `apps/web/src/{routes,fetchers,hooks,lib}`; nexus `app.rs`,
`auth/{endpoints,session,workspace}.rs`, `http/static_files.rs`, `facade/kaneo/{mod,project,task}.rs`,
`domain/{authz,models}.rs`, `tests/kaneo_support.rs`.

Install size, measured from the lockfile (not from an install — hard rule): a read-only walk of the
`importers:`/`snapshots:` sections, `/var/tmp/unified-platform/lock-slice.mjs`, run as
`node lock-slice.mjs <lockfile>`. **1190 snapshot entries, 1120 distinct names.** Per importer,
resolved instances: apps/web **231**, packages/permissions 68, packages/libs 22, apps/api 118,
apps/site 70, packages/email 24, packages/mcp 59, packages/planka-import 53, root 69.
**Web slice (apps/web + libs + permissions) = 231 of the monorepo's 310 — slicing saves 79 (25 %).**
Byte size on disk: **NEEDS VERIFICATION** (would need an actual install).

---

## Counts (all from commands above, all re-verified, not copied)

| fact | value | evidence |
|---|---|---|
| minimum install filter | `pnpm install --frozen-lockfile --filter "@kaneo/web..."` | apps/web devDeps are `workspace:*` (`apps/web/package.json`) |
| packages needing a compile step | **1** (`packages/permissions`) | libs + typescript-config have no `build` script |
| built output | `apps/web/dist` | `apps/web/Dockerfile:48,73` |
| `@kaneo/api` references in the web closure | **1**, and it is `import type` | `packages/libs/src/hono.ts:3` |
| `InferRequestType`/`InferResponseType` uses in `src/fetchers` | **94 across 42 files** | grep counts |
| kaneo facade routes | **27** | `grep -oE '"/(api\|health)…"'` on `facade/kaneo/mod.rs` |
| nexus auth routes | **9** (`+ /health`) | `auth/endpoints.rs:49…133` |
| `POST /api/auth/organization/create` | **does not exist** | absent from both route tables |

---

## SLICE-1: 17 routes (2 of them websockets)

The set that makes the **first meaningful screen — a project board** — work end to end:
`get-session`, `sign-in/email`, `organization/{list,set-active,list-members,get-active-member,
has-permission}`, `project` (list + `/:id`), `task/tasks/:projectId`, `label/workspace/:workspaceId`,
`custom-field/project/:projectId` (+ `/filter-values`), `config`, `instance/status`,
`ws/user`, `ws/:projectId`.

Evidence it is *these*: `…/dashboard/workspace/$workspaceId/project/$projectId/board.tsx:93,105,106,108,111`
(tasks, members, labels, custom fields, filter values), `$workspaceId.tsx:17` (project list),
`use-get-project.ts:12` (project detail), `dashboard/index.tsx:13,43` (workspace list + set-active),
`use-workspace-permission.ts:72,116` (every write control gated on it),
`_authenticated.tsx:13` (session guard), `auth/sign-in.tsx:59,61` (config + instance status).
Full table with per-route citations: `docs/kaneo-web.md` §5.

Write routes (`POST /api/project`, `POST /api/task/:projectId`, `PUT /api/task/move/:id`,
`PUT /api/task/status/:id`) are **not** in the render slice — the board renders without them — but
they are what the smoke script exercises.

---

## Auth model

Better-Auth wire shapes, reimplemented in Rust. Session cookie `{prefix}.session_token`, default
prefix `better-auth`, `HttpOnly; Path=/; SameSite=Lax`, `__Secure-` prefix when `NEXUS_SECURE`
(`auth/session.rs:9-12,46-53,60`). Raw token in the row, signed value in the cookie. 9 auth routes,
5 of them public (each carries its reason in `endpoints.rs:6-17`). Workspace scoping is
session-`active_workspace_id` → selector header (`x-rakazo-space-id`, `x-company-id`) → the caller's
first workspace, with a strict 403 when a selector names a workspace you are not in
(`auth/workspace.rs:68-97`).

## Realtime channels

Two websockets: `/api/ws/user` (per-user; notifications + query-cache invalidation) and
`/api/ws/:projectId` (board), each carrying `?windowId=` and the matching `X-Kaneo-Window-Id` header
(`hono.ts:10,19`; `use-user-websocket.ts:12-16`; `use-project-websocket.ts:18-22`). Client pings every
30 s; retry backoff to 30 s.

---

## Top 3 risks

1. **No workspace bootstrap — this blocks the whole vertical slice.** Sign-up creates a user and a
   session but **no `Workspace` row** (`auth/endpoints.rs:297-335`), and nexus has **no
   `POST /api/auth/organization/create`**. So `ctx.workspace_id` is `None`, `authz::scope` returns
   `Forbidden` (`domain/authz.rs:63-65`), and every project/task route answers **403** for a fresh
   browser user. The Rust tests hide this by writing `Workspace`/`WorkspaceMember` rows by hand
   (`tests/kaneo_support.rs:12-19,213-231`). kaneo's real flow calls `organization.create`
   (`use-create-workspace.ts:39`). **Only the owner can choose the fix: implement the route, mint a
   personal workspace at sign-up, or seed and declare the browser flow out of scope.**
2. **`VITE_API_URL` is baked in at build time.** No runtime re-point. Serving `dist/` from nexus
   (`NEXUS_WEB_DIR`) makes it same-origin — no CORS, first-party cookies — but costs one rebuild per
   backend address. kaneo's container solves this with a post-build rewrite
   (`apps/web/env.sh` + `env.awk`) that only recognises `KANEO_*` placeholders, so it does not
   transfer to `VITE_API_URL` as-is.
3. **The typed client is load-bearing and its type source is the API app.** `vp build` does not
   typecheck (`vite.config.ts:8-14` `vp build` vs `25-31` a separate `tsc --noEmit`), and the import
   is `import type`, so **the web builds with no `apps/api` at all** — proven by construction:
   `apps/web/Dockerfile` never copies `apps/api` (lines 21-35) and CI builds it fine. But `tsc` does
   need `AppType`, and it carries the request/response typing for 94 call sites in 42 files. A
   one-line `Hono<any,…>` stub makes the build pass while destroying that typing. Verdict in
   `docs/kaneo-web.md` §2: no action needed *unless* `apps/api` is being retired.

---

## Owner questions (fuller list in `docs/kaneo-web.md` §6)

1. Who creates the first workspace — new route, personal workspace at sign-up, or seed-only?
2. Same-origin `NEXUS_WEB_DIR` (preferred) or split-origin with CORS?
3. Is `apps/api` being retired (→ the frozen `AppType` becomes a real deliverable)?
4. Node version: the repo wants `^24.11.0 || >=26.0.0`; this box has v22.22.0.
5. Cookie posture: defaults are `secure: false`, `cross_subdomain: false`; kaneo's own cross-subdomain
   deployment uses `SameSite=None; Secure; Partitioned`.

---

## Files

* `/home/ctown/orca/workspaces/opsfold/kaneo-web-recipe/docs/kaneo-web.md`
* `/home/ctown/orca/workspaces/opsfold/kaneo-web-recipe/scripts/kaneo-smoke.sh`
* scratch: `/var/tmp/unified-platform/lock-slice.mjs`

Not produced: `kaneo-web-recipe.tsv`. The unit brief names no TSV for this unit (it is a research +
script unit); the contract TSVs (`kaneo-routes.tsv` and friends) belong to the parallel extraction
units and I did not write into their namespace. The S1 route set is tabulated with citations in
`docs/kaneo-web.md` §5.

**`scripts/kaneo-smoke.sh` is NOT RUN**: `ls target/debug/nexus` fails in both nexus worktrees and
neither has a `target/` directory — nexus is not built. Per the brief I did not build it (heavy
builds are the owner's box limit; `cargo-slot` was available at `~/.local/bin/cargo-slot` and unused).