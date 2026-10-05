# Handoff: TWN Ghost blog estate — hardening, monitoring, credential plane

You are taking over from a pi session that did the diagnostic and remediation work on two
production Ghost blogs. Read this whole brief before touching anything. Nothing here is
theoretical — every claim was established by running a command, and the commands are given.

Operately (the system of record for this portfolio) is already up to date — read the
discussion threads, they carry the full detail and the reasoning behind each decision:

- Project `ghost-blog-ghost-tiic-10-HNp6VRx6jPg32oK3MRfl8T` — "Ghost blog (ghost-tiic) upgrade to 6.67.0"
  - discussion `upgrade-result-ghost-6-67-GWYDZzF7wFr1xefPTPZnBq`
  - discussion `auto-updates-ghost-wazuh-B05WcyRe3KaZBrQ3kFqGzY`
- Project `ghost-blog-ghost-tas-ct-5-Ja16NBpA2Nux5QNwafYHS` — "ghost-tas-cloud upgrade to 6.67.0"
- Project `fleet-methodology-for-the-80Qa5SMnCHdH9MwozHIBu` — research proposal
- Project `credential-plane-kleis-CI2jpug5E8l65CGpmh6JHU` — credential plane
- Proposal doc on disk: `~/projects/planning/2026-10-04-fleet-methodology.md`

Space is **Tasmanian Cloud** (`tasmanian-cloud-BTibc0U0d5z69WLlGykTN5`). Create tasks there
before substantive work; that is a workspace rule, not a suggestion.

---

## 0. DO THIS FIRST — an exposed credential

Both hosts run:

```
cloudflared tunnel run --token eyJ...
```

The tunnel token is therefore **world-readable in `ps` to any local user on both boxes**.
One of them was already printed into the prior session's transcript by a `ps` command run
while diagnosing box 2. Treat both tokens as compromised.

Task: move cloudflared to file-based or env-based tunnel credentials so the token leaves
the process table, then **rotate both tokens** in the Cloudflare dashboard. This outranks
everything else in this brief. Verify with `ps aux | grep cloudflared` showing no `--token`.

---

## 1. The two hosts

| | ghost-tiic | ghost-tas-cloud |
|---|---|---|
| Where | bare host, ssh `root@10.5.45.38` | LXC **CT 5455** on Proxmox host `twnhost2` (`root@10.0.101.3`) |
| Reach | direct ssh as root | **no direct ssh** — use `pct exec 5455 -- bash -lc '...'` |
| URL | `https://blog.tiicare.com.au` | `https://blog.tasmanian.cloud` |
| Port | 2368 | 2369 |
| Ghost | 6.67.0 | 6.67.0 |
| Node | **24.21.0** | **22.23.2** |
| Service user | `ghost-user` | **`ghost` (uid 999)** — see §5 |
| Wazuh agent | ID 034 | ID 035 |

Wazuh manager: **10.0.3.9**, Proxmox CT 103 on twnhost2, v4.14.5, single node
(`cluster` disabled), reached via `pct exec 103 -- ...`.

---

## 2. Already done and working — do not redo

**Ghost upgrade.** Both hosts were on older versions (6.38.0 and 6.19.1) and are now on
6.67.0. Backups: `/var/backups/ghost-upgrade/` (mysqldump + config.production.json).
Old version dirs retained in `/var/www/ghost/versions/` for rollback.

**Root cause you should know about:** Ghost 6.67.0 requires Node `^22.23.1 || ^24.20.0`.
NodeSource `node_22.x` tops out at 22.22.2, so ghost-tiic's repo was repinned to
`node_24.x`. Do not "fix" this back.

**`unattended-upgrades`** installed on both, security-origin only, with **`nodejs`
blacklisted on purpose** — apt must never swap the Node major under a production blog.
Files: `/etc/apt/apt.conf.d/20auto-upgrades`. If you rewrite this file, keep the
`APT::Periodic::*` block or the timers silently stop.

**`ghost-autoupdate`** — `/usr/local/sbin/ghost-autoupdate`, weekly Sunday 04:00 via
`ghost-autoupdate.timer`, runs as `ghost-user`. It checks the latest Ghost's `engines.node`
against the running Node and **refuses if unsatisfied** (exit 10), applies the §5
permission repair after updating, then health-checks service + live site URL. Structured
log: `/var/log/ghost-autoupdate.log`. Engine checker: `/usr/local/lib/ghost-engine-check`.

**Wazuh agents** on both hosts. Agent-side `ossec.conf` carries a managed block
(marker: `Ghost blog monitoring (managed block: ghost-wazuh-deploy)`) with three
localfiles (Ghost JSON production log, `*error.log`, autoupdate log) and FIM on
`config.production.json`, `ghost_localhost.service`, `ghost-autoupdate`,
`ghost-engine-check`, `sudoers.d/ghost-update`, and `content/settings/`.
Deploy helper: `~/projects/.agent-work/scratch/ghost-update/ghost-wazuh-deploy.sh`.

**Wazuh custom decoder + 16 rules on the MANAGER** — `/var/ossec/etc/decoders/local_ghost_decoders.xml`
and `/var/ossec/etc/rules/local_ghost_rules.xml`. Rule ids 100200-100235. Covers 4xx/5xx,
admin brute force (5-in-5-min), app errors by bunyan level, autoupdate outcomes, and the
known-dead ActivityPub noise pinned low. **Verified live end-to-end**: real 404s on both
blogs produced `100212 level 5` on the manager.

---

## 3. Known non-issues — do not waste time on them

**The ActivityPub boot error is unfixable and harmless.**
```
ERROR Could not get webhook secret for ActivityPub SyntaxError: Unexpected token '<'
```
It is NOT the proxy (Cloudflare passes the request through — `x-powered-by: Express` and a
`cf-ray` header are both present). Ghost 6 does not ship `@tryghost/activitypub`, so
nothing serves `/.ghost/activitypub/v1/site/` and Ghost 404s it with an HTML body, which
the leftover `ActivityPubServiceWrapper` then fails to parse on every boot forever.
Verified against the npm registry: `ghost@5.100.0` depends on it, `6.0.0` through `6.67.0`
do not. Every gate (`social_web=true`, `is_private=false`, custom domain, no subdir) passes;
there is nothing behind them. Already handled by rules 100201/100202 at level 3.

**The update "hang" was a tooling artefact.** `ghost update` stalled at "Restarting Ghost"
because the SSH session that owned the `script` pty died, leaving the CLI writing to a
terminal with no reader. Not a slow install. Poll long remote work; never block on it.

---

## 4. The actual gap: nothing is in version control

```
$ rg -i "ghost-tiic|ghost-tas-cloud|10\.5\.45\.(38|26)" -g '*.ini' -g '*.yml' -g '*.toml' ~/projects
(no hits)
```

**Neither host is in any inventory.** Everything in §2 is hand-applied over SSH and
unversioned. Phase 0 of the methodology doc is the real work: get both hosts into an
inventory and turn all of §2 into Galvanize/Ansible roles.

The substrate is **Galvanize** — private, `git@github.com:Tasmanian-Cloud/Galvanize.git`,
local checkout `~/projects/tasmanian-cloud/runtime/Galvanize`. Crates include
`galvanize-playbook` (ansible), `-inventory`, `-conn-ssh`, `-k8s`, `-helm`, `-tofu`, and
`galvanize-vault`. `saga` shows the canonical way to depend on it:

```toml
galvanize-playbook = { path = "../tasmanian-cloud/runtime/Galvanize/crates/galvanize-playbook" }
```

Note: an unauthenticated GitHub API returns "Not Found" for Galvanize. It is private, not
missing. Don't repeat that mistake.

**Gate for any role you write:** a second `ansible-playbook --check` must report zero
changes. Non-idempotence is the failure mode to design against.

---

## 5. The trap that will bite you on ghost-tas-cloud

**Ghost-CLI creates the new version directory `drwx------` / `-rw-r-----`, owned by
`ghost-user`.** On ghost-tas-cloud the service runs as **`ghost` (uid 999)**, so after an
update the service cannot read its own code:

```
Error: Cannot find module '/var/www/ghost/current/index.js'   (x5, then start-limit-hit)
```

The pre-existing 6.19.1 dir was `drwxr-xr-x`, which is why this never surfaced before.
`ghost-autoupdate` now handles it with `chmod -R a+rX` after every update. **If you ever
run `ghost update` by hand on that box, do the same or the site goes down.**

---

## 6. Credential plane — what exists and the gap

**kleis** is the credential plane (`put_secret`, OpenBao-backed on sangdb, `kv + rel + fold`).
**`galvanize-vault`** is *Ansible Vault* (not HashiCorp) in pure Rust: AES256,
PBKDF2-HMAC-SHA256, HMAC-SHA256, zeroize'd, wire-compatible with `ansible-vault`.

Neither had a password generator, so one was written:

**`~/projects/.agent-work/scratch/secretsmith/`** — 9 tests, all green.
Alphabet **`A-Z a-z 0-9 ! - +`** (65 symbols), default length 24 = **144.5 bits**,
rejection sampling so it is unbiased (naive `% 65` biases the first 61 symbols),
never emits a leading `-` or `!` (they read as CLI flags), prints to **stdout only** so it
can be piped into kleis and never lands on disk.

Known sharp edges, documented in the module: `!` needs single-quoting in an interactive
`set -H` shell; a leading `-`/`!` would be read as a flag.

Task: **give it a home** — a `galvanize-vault gen` subcommand or a kleis helper. It is
currently in scratch and is not in either repo.

### Credential census (names and counts only — no values were written anywhere)

Per host, identical on both:

| Class | Count |
|---|---|
| Ghost config secrets (db password, smtp password) | 2 |
| Ghost config identifiers (mail auth user — not a secret) | 1 |
| Local accounts with a password hash | 6 |
| MariaDB users with a password set | 3 |
| cloudflared tunnel tokens in `ps` | 1 (see §0) |
| Wazuh agent key (client.keys) | 1 |
| TLS private keys on disk | 3 (box 1) / 5 (box 2) |
| **ansible-vault files present** | **0** |
| **kleis config on host** | **0** |

Both DB passwords are 1-15 chars — rotate them during migration regardless of destination.

Census tooling (prints names + length class only, never values):
`~/projects/.agent-work/scratch/ghost-update/secret-inventory.py` and `cred-census.sh`.

---

## 7. Rust substrate — two bounded repairs before you can rely on it

**`fleet-daemon` does not build.** Two independent failures: it is not a member of the
`~/projects` workspace, and `fleet-health`'s git dep on `Tasmanian-Cloud/Galvanize.git`
cannot resolve `galvanize-conn-ssh` because the repo is private. The crate **exists
locally** — a path or SSH dep fixes it (see §4). Do not rewrite anything.

**dialkey's test suite does not compile.** `cargo check` on `~/projects/transport` passes;
`cargo test` dies with:
```
error[E0407]: method `raw_halves` is not a member of trait `Connection`
  --> src/edge_proxy.rs:566
```
Commit `f2d67d7 wip(raw_halves)` moved `raw_halves` onto `NativeConnection` and left a
trait impl behind. ~15 lines. Until fixed, dialkey's 12 tests do not run, so its
correctness rests on inspection.

**`fleet-health` has no HTTP probe** — only `cpu_baseline`, `drbd_probe`, `proxmox_probe`,
all host-level. fleet-daemon therefore cannot answer "does the blog return 200", which is
the only question worth asking.

**dialkey is not a dead man's switch.** It is signed-DNS discovery, `RECORD_TTL = 300`:
absence is detectable, but nothing consumes the absence. The deliverable is the consumer.

---

## 8. Wazuh 4.14 traps — every one of these fails *silently*

Cost real time. All now documented in the rules file header.

1. **`level` must be an attribute** of `<rule>`. A `<level>` child element makes analysisd
   parse a second id-less rule: `No rule id or level specified for rule '0'`.
2. **Rule ids are plain integers.** Legacy `id="100200,100"` is rejected.
3. **`<decoded_as>` and `<field>` in the same rule never fire.** Field tests belong on a
   child rule via `if_sid`.
4. **`log_format=json` uses the built-in `json` decoder.** You cannot claim it with a
   custom decoder name; a decoder with only `<plugin_decoder>JSON_Decoder</plugin_decoder>`
   and no `prematch` is rejected.
5. **Regex alternation with parentheses breaks parsing.** `^(401|403)$` → syntax error.
   `^40[13]$` is equivalent and valid.
6. **`frequency`/`timeframe` are attributes; `same_field` is a child element.** Each fails
   in the other position.
7. **Decoder files are bare root `<decoder>` elements** — a `<decoders>` wrapper is invalid.
8. **`<label key="X">` naming a decoder absent from the agent silently drops every event**
   from that localfile. Agents ship no custom decoders.
9. A log line **starting with an ISO timestamp** is swallowed by the built-in syslog
   decoder, so a custom prematch anchored elsewhere never runs. The autoupdate line leads
   with a fixed `GHOSTAUTOUPDATE` token for this reason.
10. Ghost's log filenames differ between the boxes: `https___blog_tiicare_com_au__production.log`
    (two underscores) vs `https___blog_tasmanian_cloud_production.log` (one). The glob is
    `*production.log`.

Validate before restarting the manager:
`cd /var/ossec && /var/ossec/bin/wazuh-analysisd -t`. Test rules with `wazuh-logtest`
(manager only) feeding one event and no trailing `q` — a trailing `q` prints
"No decoder matched" and makes your probe lie to you.

---

## 9. Open security finding

**Wazuh agent registration is unauthenticated.** The manager has no `agent.use_pass`, and
`authd` listens on 1515 with `use_source_ip: no`. Any host that can route to
10.0.3.9:1515 can register as an agent and inject events into the alerting pipeline.
Deliberately not changed — it needs a key-distribution decision and affects the whole
estate, not these two boxes.

---

## 10. Working files — ALL IN SCRATCH, NONE IN GIT

`~/projects/.agent-work/scratch/ghost-update/`
- `ghost-autoupdate`, `ghost-autoupdate.service`, `ghost-autoupdate.timer`
- `ghost-engine-check`
- `ghost-wazuh-deploy.sh` (agent config + FIM deploy, idempotent)
- `local_ghost_rules.xml`, `local_ghost_decoders.xml`
- `20auto-upgrades`
- `secret-inventory.py`, `cred-census.sh`, `inspect.py`

`~/projects/.agent-work/scratch/secretsmith/` — the generator.
`~/projects/.agent-work/scratch/fleet-build-test/` — a throwaway copy used to prove
fleet-daemon does not build; delete it.

**Moving these into Galvanize as roles is Phase 0 and is the highest-value next step.**
Until then the estate has no declared desired state.

---

## 11. Sensible order of work

1. **§0 cloudflared token exposure + rotation.** Urgent, small, independent.
2. **§6 give secretsmith a home** in galvanize-vault or kleis, and wire generation into
   the credential flow.
3. **Phase 0: inventory + roles** (§4). Everything else depends on this.
4. **Phase 1: alert on a MISSING autoupdate run.** The current rules alert on what a run
   *reported*; nothing alerts when a run never happens. Small, cheap, real gap.
5. **§7 the two bounded Rust repairs**, then deploy fleet-daemon with an HTTP probe.
6. **§9 authd password**, once someone owns key distribution.

## House rules that will bite you

- **Never write anything to `/tmp`.** Scratch goes under `~/projects/.agent-work/scratch/`.
- **Never print or log a secret value.** Piping straight into kleis is fine. The prior
  session had to add `wazuh` to group `adm` so the agent could read the autoupdate log
  without loosening its mode.
- Create/record Operately work in **Tasmanian Cloud** before substantive changes.
- A claim without a command behind it is not a measurement. Cite the command.
