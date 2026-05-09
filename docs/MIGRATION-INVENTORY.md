# Sanguinehost Migration Inventory

Slow-deprecation plan for moving AI/agent code from `Tasmanian-Cloud`,
`TWN-Systems`, and TWN's GitLab into `sanguinehost`. Old repos stay
alive (NOT archived) with redirect READMEs while consumers migrate.

Generated 2026-05-09. Excludes: `amie`, `openfang` (per user direction).

---

## Already-owned sanguinehost repos (reference)

| Repo | Role | Status |
|---|---|---|
| `aim` | Agent IdP + RFC 8693 broker | Skeleton pushed |
| `agent-identity-resolver` | Realm-aware JWT resolver | Placeholder |
| `agent-classify` | Realm + delegation ACL gate | Placeholder |
| `agent-memory` | `agent-memory-audit` + `agent-memory-conv` | Placeholder |
| `agent-ast-index`, `agent-embed`, `agent-harness`, `agent-bootstrap`, `agent-context-router`, `agent-rtk-middleware`, `agent-wiki`, `caveman-rs` | ferrousgate platform crate extractions | Placeholder |
| `wimse`, `agent-attestation` | Future iter-18/19 | Placeholder |
| `authzed-rs` | SpiceDB gRPC client | Placeholder |
| `arxiv-search` | MCP server (Rust) | Live |
| `youtube-transcript-search` | MCP workspace (Rust + Cloudflare Worker) | Live |
| `claude-code-config` | Claude Code config fork | Live |

---

## Inventory: repos to migrate

### Wave 1 — non-blocking, can move now

| Source | Local path | Category | Migration target | Notes |
|---|---|---|---|---|
| `gitlab.tas.twn.network/twn/ai-agent-stack` | `~/projects/ai-projects/agent-stack/` | AI harness (deploy infra) | New: `sanguinehost/agent-stack` | Docker-compose for deploying Paperclip + OpenFang. NetBird mesh + Pangolin TLS. ~50 LOC of yaml + deploy.sh. Independent of ferrousgate iter-13/13b. |
| `TWN-Systems/ai-org` (Obsidian vault) | `~/projects/twn-group/twn-ai-organization/` | AI governance docs | New: `sanguinehost/ai-handbook` *(merge with existing `sanguinehost/ai-handbook` fork)* | Existing `sanguinehost/ai-handbook` is a fork of an external handbook. The TWN Obsidian vault contains org-specific governance + planning. Decision: merge unique content into a sanguinehost-specific section of `ai-handbook`, or split into `sanguinehost/ai-org-vault` if the vault structure must be preserved. |
| `TWN-Systems/arxiv-search-rs-mcp` (already redirects to `sanguinehost/arxiv-search`) | `~/projects/ai-projects/arxiv-search-rs-mcp/` | MCP server | `sanguinehost/arxiv-search` (already migrated) | Repo redirects on GitHub. Add deprecation README to make it explicit. |
| `TWN-Systems/youtube-transcript-mcp-rust` (already redirects to `sanguinehost/youtube-transcript-search`) | `~/projects/ai-projects/youtube-transcript-mcp/`, `~/projects/ai-projects/youtube-transcript-mcp-rust/` | MCP server | `sanguinehost/youtube-transcript-search` (already migrated) | Repo redirects on GitHub. Add deprecation README. Local checkouts have stale GitLab remotes; switch to GitHub. |

### Wave 2 — needs ferrousgate iter-13/13b merged first

| Source | Local path | Category | Migration target | Notes |
|---|---|---|---|---|
| `Tasmanian-Cloud/ferrousgate` `crates/gateway-identity-resolver` | `~/projects/twn-group/ferrousgate/crates/gateway-identity-resolver/` *(does not exist yet — lands with iter-13)* | Identity | `sanguinehost/agent-identity-resolver` | Bottleneck. iter-13 PR #24 must merge. |
| `Tasmanian-Cloud/ferrousgate` `crates/gateway-classify` | `~/projects/twn-group/ferrousgate/crates/gateway-classify/` | Security (ACL) | `sanguinehost/agent-classify` | Includes iter-13b's `DelegatedSpiceDBClassifier`. PR #25. |
| `Tasmanian-Cloud/ferrousgate` `crates/gateway-memory` + `gateway-memory-backend` | `~/projects/twn-group/ferrousgate/crates/gateway-memory*` | Memory | `sanguinehost/agent-memory` (rename to `agent-memory-audit` + `agent-memory-conv`) | Two crates, one repo, deliberately disjoint storage. |
| `Tasmanian-Cloud/ferrousgate` `crates/authzed-rs` (vendored) | `~/projects/twn-group/ferrousgate/crates/authzed-rs/` | Security | `sanguinehost/authzed-rs` | Resolves the ISSUES.md sibling-path pattern. |
| `Tasmanian-Cloud/ferrousgate` `crates/gateway-ast-index`, `gateway-embed`, `gateway-harness`, `gateway-bootstrap`, `gateway-context-router`, `gateway-rtk-middleware`, `gateway-wiki`, `caveman-rs` | `~/projects/twn-group/ferrousgate/crates/*` | AI harness / middleware | One repo per crate (placeholders already created at sanguinehost) | Non-identity-touching extractions; technically Wave 1 if we don't mind breaking ferrousgate's workspace temporarily. Bundle with Wave 2 to minimize churn. |
| `tasmanian-cloud/infrastructure/recipes/spicedb/twn-aim-schema.zed` | `~/projects/twn-group/tasmanian-cloud/infrastructure/recipes/spicedb/twn-aim-schema.zed` | Security (schema) | Move to `sanguinehost/agent-classify` (or `sanguinehost/aim`) | Lives in `tasmanian-cloud` today; logically belongs with the consumers. |

### Wave 3 — needs design work

| Source | Local path | Category | Migration target | Notes |
|---|---|---|---|---|
| `~/projects/ai-projects/twn-rust-mcp` | local-only (no remote) | MCP | New: `sanguinehost/twn-mcp-rust` *(or fold into ferrousgate as Pattern A modules)* | Unified MCP server, 27 tools, 7 capability domains (gitlab, observability, security, postgres, qdrant, hosting). Not yet pushed anywhere. Decision: stand-alone repo, or merge into ferrousgate module shims + ferrousgate's gateway? Likely the latter — its tools are exactly what ferrousgate's Pattern A modules cover. |
| `~/projects/ai-projects/twn-mcp` | local-only, has `ARCHIVED.md` | MCP (deprecated) | None — already self-archived | TypeScript/Bun version, superseded by `twn-rust-mcp`. No migration; let it die in place. |
| `~/projects/ai-projects/twn-gateway` | local-only, has `ARCHIVED.md` | Gateway (deprecated) | None — already self-archived | Predecessor to ferrousgate. Let it die in place. |

### Out of scope (explicit user exclusions or third-party)

| Source | Why excluded |
|---|---|
| `~/projects/ai-projects/amie-project/` | User: "fuck off amie" |
| `~/projects/ai-projects/agent-stack-upstream/openfang/` (`RightNow-AI/openfang`) | User: "fuck off openfang" — third-party upstream anyway |
| `~/projects/ai-projects/agent-stack-upstream/paperclip/` (`paperclipai/paperclip`) | Third-party upstream (paperclip-ai); we deploy it via agent-stack but don't maintain it |
| `~/projects/twn-group/tasmanian-cloud/` | Cloud platform, not for migration. (Sub-paths like the SpiceDB schema move via Wave 2 entries above, but the repo itself stays.) |
| `~/projects/twn-group/twn-msp/` | MSP portal, not AI |
| `~/projects/twn-group/twn-marketplace/`, `twn-awesome-libraries/`, `publications/`, `netverify/` | Not AI / agent code |

---

## Proposed new sanguinehost repos (3)

| Name | Scope | Source |
|---|---|---|
| `agent-stack` | Docker-compose deployment stack for Paperclip + OpenFang on a VPS. Pangolin TLS, NetBird mesh, .env scaffolding. Deploy script. | `gitlab.tas.twn.network/twn/ai-agent-stack` |
| `ai-org-vault` *(or merge into `ai-handbook`)* | Obsidian vault for AI governance + org chart + agent training plans. | `TWN-Systems/ai-org` |
| `twn-mcp-rust` *(or fold into ferrousgate)* | Unified MCP server, 27 tools across gitlab/observability/security/postgres/qdrant/hosting. OIDC + Cedar policy + audit trail. | `~/projects/ai-projects/twn-rust-mcp/` (no remote yet) |

The third one is genuinely a design call: standalone or fold into ferrousgate. My recommendation: fold the tools as additional `modules/mod-*` crates in ferrousgate (matches the existing pattern A architecture) and don't create a separate repo. The "27 tools as one binary" approach is a parallel design that conflicts with ferrousgate's per-module model.

---

## Migration phases summary

```
Wave 1 (now):          4 repos       3 already redirecting on GitHub; agent-stack + ai-org-vault are net-new at sanguinehost
Wave 2 (post iter-13): 6 extractions  All from ferrousgate; placeholders already in place
Wave 3 (design call):  3 repos        Decision needed on twn-rust-mcp; the other two are deprecated already
─────────────────────────────────────
Total:                 13 active migration units
```

---

## Slow-deprecation README template

Paste into the deprecated repo's README, top-of-file. Keep the rest of
the README intact below this banner so external consumers can still
find context.

```markdown
> **🚚 This repository is being slowly deprecated — not archived.**
>
> The work has migrated to [`sanguinehost/<TARGET>`](https://github.com/sanguinehost/<TARGET>).
>
> This repo remains available (read-only updates only) while
> downstream consumers migrate. Issues and pull requests will be
> redirected to the sanguinehost repo. New work happens there.
>
> **Last activity in this repo**: <YYYY-MM-DD>
> **Migration tracking**: sanguinehost/<TARGET>#<issue-number>
>
> Why not archive? Existing references (vendor docs, talks, papers,
> stack-overflow links) still point here. We keep the repo alive so
> those references redirect cleanly to the sanguinehost target via
> this README. The repo will be archived no earlier than 12 months
> after every direct dependency has migrated.
```

---

## Per-repo deprecation actions (Wave 1 ready)

For `TWN-Systems/arxiv-search-rs-mcp`:
```bash
# In a clone of the repo:
git checkout main
# Replace README.md with the deprecation banner pointing to sanguinehost/arxiv-search
git commit -m "docs: deprecation notice — migrated to sanguinehost/arxiv-search"
git push
```

For `TWN-Systems/youtube-transcript-mcp-rust`:
Same shape, target `sanguinehost/youtube-transcript-search`.

For `gitlab.tas.twn.network/twn/ai-agent-stack`:
1. Create `sanguinehost/agent-stack` (private)
2. Subtree-import or git-mirror the GitLab repo
3. Replace the GitLab README with the deprecation banner
4. (Optional) Disable GitLab CI on the GitLab side; sanguinehost picks up

For `TWN-Systems/ai-org`:
Decision needed: separate `ai-org-vault` repo, or merge into the
existing `sanguinehost/ai-handbook` (which is itself a fork of an
upstream handbook). My recommendation: separate repo. The vault has
its own naming convention (Obsidian; kebab-case files; per-folder
hierarchical taxonomy) that would clash with the upstream handbook's
structure.

---

## Top 3 surprises

1. **`twn-rust-mcp` is unpushed.** It exists locally with 27 tools and
   a full README but has no git remote. This is a Wave 3 design call,
   not a mechanical migration. Folding it into ferrousgate as
   `modules/mod-*` extensions is structurally cleaner than spawning
   a new repo.

2. **`TWN-Systems/arxiv-search-rs-mcp` and `youtube-transcript-mcp-rust` already redirect.** The migration to sanguinehost happened earlier; we just haven't added the deprecation README to make it explicit. Easy quick win.

3. **`twn-ai-organization` (the Obsidian vault) is a documentation-and-planning corpus, not code.** Treating it as a sanguinehost repo means committing to the vault stays a maintained artefact rather than a snapshot. If TWN governance docs aren't being actively maintained, the better play might be to extract the AI-specific subset and let the rest stay at TWN-Systems.

---

## What I would NOT do (yet)

- Migrate `~/projects/ai-projects/twn-rust-mcp/`. Get the design call first; folding into ferrousgate is the recommended path and avoids a stranded repo.
- Touch `tasmanian-cloud` or `twn-msp`. They are not AI repos and migrating any of their content would create more confusion than value.
- Archive any repo, ever. Per user direction: deprecate slowly, leave the lights on.
