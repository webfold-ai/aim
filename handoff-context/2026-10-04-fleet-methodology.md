# Fleet methodology for the Tasmanian Cloud blog estate

Status: **proposal**, grounded in a read of the repo on 2026-10-03/04 and in the
Ghost upgrade + monitoring work done that night. Every claim below is marked with how
it was established. Nothing here is deployed.

## 0. Why this document exists

The two Ghost blogs were upgraded and hardened by hand over SSH. In the process one
fact dominated everything else:

```
$ rg -i "ghost-tiic|ghost-tas-cloud|10.5.45.(38|26)" -g '*.ini' -g '*.yml' -g '*.toml' .
(no hits — the only match in the whole tree is a blog-agents MCP config)
```

**Neither managed host is in any inventory.** Every timer, sudoers drop-in, Wazuh block
and unattended-upgrades policy applied that night is hand-applied and unversioned. The
next rebuild, the next LXC migration, or the next person will not reproduce it, and no
one can tell the difference between "configured" and "drifted".

That is the gap. Not Ghost, not Wazuh, not monitoring — **there is no declared desired
state for this estate**.

## 1. What the candidate substrates actually are today

| Component | What it is | Established by | Deployable today? |
|---|---|---|---|
| `transport` / `dialkey` | Signed-DNS capability records (pkarr + signed_dns), `publish`/`resolve`, `RECORD_TTL = 300` | `cargo check` → **exit 0** | Library yes; **test suite does not compile** |
| `transport` test suite | 12 dialkey unit tests incl. pkarr interop | `cargo test dialkey` → `E0407: method raw_halves is not a member of trait Connection` | **No** |
| `fleet-health` | Node/workload probes: `cpu_baseline`, `drbd_probe`, `proxmox_probe` | `ls src/`, grep | Crate exists; **no HTTP probe** |
| `sre-alerting` | `AlertSink` with `WebhookSink` / `TracingSink` | `fleet-daemon/src/main.rs:44` | Usable |
| `fleet-daemon` | Timer loop: probes + `sre-alerting`, `ALERT_WEBHOOK_URL` optional | 661 lines, 9 tests, `cargo check` | **No** — two independent failures |
| `service-twin` | Alias join across systems; `dialkey` as endpoint identity | `service-twin/src/lib.rs:36-45` | Crate exists, no live use found |
| Wazuh manager | 4.14.5 at 10.0.3.9 (CT 103), 33+ agents | `wazuh-control info`, alerts verified | **Yes, in production, verified tonight** |
| Ansible | What actually configures hosts estate-wide (`tas-cloud-meteroid/ansible`) | inventories present | **Yes, in use** |

### 1.1 `fleet-daemon` cannot be built by anyone outside Tasmanian-Cloud

```
$ cargo check          # in ~/projects/fleet-daemon
error: current package believes it's in a workspace when it's not
        workspace: /home/ctown/projects/Cargo.toml

$ cp -r fleet-daemon scratch/ && printf '\n[workspace]\n' >> Cargo.toml && cargo check
error: no matching package named `galvanize-conn-ssh` found
  location: Git repository https://github.com/Tasmanian-Cloud/Galvanize.git
  required by: fleet-health (Ptyktos/fleet-health#4cf06114)
```

Two failures, not one: it is not a member of the `~/projects` workspace, and its
transitive git dependency `galvanize-conn-ssh` is not served by that repository any
more. This is the LF-18 failure mode — a canonical home that only reproduces for one
person's checkout.

### 1.2 The dialkey test suite is broken on `main`

`cargo check` passes; `cargo test` does not compile. The most recent commit is
`f2d67d7 wip(raw_halves): keep the escape hatch inherent on NativeConnection`, which
moved `raw_halves` onto `NativeConnection` but left a trait impl in
`src/edge_proxy.rs:566` declaring a method the `Connection` trait (`src/lib.rs:126`)
no longer has. ~15 lines, one method — but until it is fixed, **the 12 dialkey tests do
not run**, so dialkey's correctness claim rests on inspection rather than execution.

### 1.3 dialkey is not a dead man's switch

It is signed-DNS discovery with a 300-second TTL. That gives exactly one property the
rest of this estate lacks:

> If the publisher stops renewing, the record silently disappears after 300 s.

Absence is the signal. **But nobody consumes the absence**, so no page is raised. The
piece that turns "the record vanished" into "a human was told" does not exist yet, and
that piece — not the discovery primitive — is the actual deliverable.

## 2. The methodology

Five properties, in dependency order. Each is only worth building once the previous one
holds, which is why the "obvious" first move (adopt fleet-daemon) is the wrong one.

### P1 — Inventory before everything

One inventory, in git, naming every host/VM/LXC with its roles. Nothing else scales
until this exists, and it is an afternoon's work rather than a project. It is also the
artifact that makes drift *visible*: a host that is not in the inventory is a host
nobody is responsible for.

### P2 — Desired state in git, applied by convergence

Everything hand-applied on 2026-10-03 becomes roles: `20auto-upgrades`,
`ghost-autoupdate.{sh,service,timer}`, `ghost-engine-check`, the scoped sudoers
drop-in, the Wazuh `ossec_config` block, the manager-side decoder and rules.

Use Ansible, because it is already what this estate uses and because a role that
changes state on its second run is a bug you can catch mechanically. **Gate: a second
`ansible-playbook --check` must report zero changes.** That is the apeiron mutation
control applied to configuration — a role that is not idempotent fails the gate.

### P3 — Three detection planes with different blind spots

One plane cannot see its own outage. This is the load-bearing part of the design:

| Plane | Sees | Blind to | Status |
|---|---|---|---|
| Wazuh | host + edge: logs, FIM, syslog | host dead, network partition | **Deployed and verified** |
| fleet-daemon / fleet-health | service truth ("does the URL return 200") | any single host | Needs an HTTP probe |
| dialkey TTL | **absence** — a publisher that stops renewing | nothing, if a consumer exists | Library real, consumer missing |

Keep Wazuh. It is deployed, correct at its job, and ~35 agents depend on it. Rebuilding
it in Rust would be a rewrite with no operational gain.

### P4 — Every timer is itself monitored

A job that silently stops is the most common failure in this shape of system, and it is
invisible by construction. Two mechanisms, in increasing cost:

1. **Cheap, today:** a rule that alerts on *staleness* — "no `msg=up_to_date` from
   ghost-tiic in 8 days". Today the Wazuh rules (100232/100234/100235) alert on what a
   run *reported*; they do not alert when a run *never happened*. That gap is real and
   cheap to close.
2. **Proper:** the timer renews a dialkey record; a watchdog consumer treats a missing
   record as an incident. This is the cronitor/healthchecks shape, and it is the piece
   dialkey is genuinely good for.

### P5 — Identity, not addresses

Hardcoded URLs are how `blog.tasmanian.cloud` ended up in two places that could disagree.
`fleet-daemon/ARCHITECTURE.md` states the property that matters:

> a plane's dialkey *is* its pkarr namespace, so a process holding one plane's key
> cannot address another's — not denied, unexpressible.

Give each blog instance a dialkey; publish it from the updater; have monitors and rules
key on that identity. This is also the natural join key for `service-twin`, which
already models `endpoint: dialkey, hostname, or service address` as one alias family.

## 3. Proposed shape

```
                    ┌─────────────────────────────────────────┐
                    │  git: inventory + roles (Ansible)      │  ← P1, P2
                    │  converges desired state onto hosts    │
                    └───────────────┬─────────────────────────┘
                                    │ applies
        ┌───────────────────────────┼───────────────────────────┐
        ▼                           ▼                           ▼
  ghost-tiic                  ghost-tas-cloud              (next host…)
  ├ ghost-autoupdate.timer    ├ ghost-autoupdate.timer
  │   └ renews dialkey        │   └ renews dialkey
  ├ Wazuh agent               ├ Wazuh agent
  └ publishes:                └ publishes:
      dialkey/blog.tiicare        dialkey/blog.tasmanian
      /metrics under it          /metrics under it
                    ▲                           ▲
                    └───────── consumers ───────┘
                        ├ sre-alerting  → webhook  (P3, plane 2)
                        └ watchdog     → absence   (P4, plane 3)
```

The two planes a consumer reads — a metrics endpoint and a capability record — sit
inside one dialkey namespace, which is what `ARCHITECTURE.md` argues for and why the
split between HTTP scrape and transport control is not a compromise here.

## 4. Phasing, with the gate that closes each phase

| Phase | Work | Gate to close it |
|---|---|---|
| **0** | Both boxes into inventory; tonight's config committed as roles | second `--check` run reports zero changes |
| **1** | Close the P4 gap: Wazuh rules for a *missing* autoupdate run | silence the rule and confirm it fires |
| **2** | Repair `fleet-health` (HTTP probe) + `fleet-daemon` build (workspace member + `galvanize-conn-ssh`) | `cargo check` + `cargo test` green from a clean clone |
| **3** | Repair `transport` test build (`edge_proxy.rs:566`) | `cargo test dialkey` green; 12 tests executing |
| **4** | Deploy `fleet-daemon` on both boxes, `ALERT_WEBHOOK_URL` set | a real outage produces a real page |
| **5** | dialkey per service + watchdog consumer | kill a publisher, watch the page arrive |
| **6** | Wazuh authd password (the open finding from the monitoring work) | new host enrollment documented and tested |

Phases 1 and 3 are small and unblock everything else. Phase 2 is the gate on the whole
Rust substrate: until `cargo check` passes from a clean clone, no plan should depend on
`fleet-daemon` existing.

## 5. Decisions needed from a human

1. **Ansible or Nix for desired state?** This document assumes Ansible because the
   estate already uses it. If the intent is to converge on the Rust substrate instead,
   P2 changes shape and the phases reorder.
2. **Who owns enrollment?** Phase 6 (authd password) needs a key distribution decision
   for whoever adds hosts next.
3. **Is `fleet-daemon` still the intended home**, given `tasmanian-cloud/runtime/
   hosting-runtime` is the tree it was extracted from and that tree still exists? Two
   homes for the same service is how the galvanize dependency rotted unnoticed.

## 6. Explicitly not done

- No phase of the above is implemented. This is a proposal.
- `~/projects/.agent-work/scratch/ghost-update/` holds tonight's scripts. They are
  scratch, not under version control, and Phase 0 is what moves them into a repo.
- `TWN-UTILITY-SYSTEM-SPEC.md` §"Convergence Properties" reads as ML-flavoured prose
  (stationary distributions, predictive processing) rather than operational convergence
  semantics. It was not used as a source for this methodology.
