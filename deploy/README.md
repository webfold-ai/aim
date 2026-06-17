# deploy/ — provision + configure

Same shape as `databend-deploy/deploy/` and `lakehouse-deploy/deploy/` — `tofu` makes the box,
`ansible` puts the stack on it. (You can also skip both and just `cargo run -p pii-svc` or
`docker compose up -d --build` by hand — see `../README.md`.)

**For Kubernetes**, use the Helm chart in [`../charts/pii-svc/`](../charts/pii-svc/)
instead — this `deploy/` is the single-VM (Docker Compose) path.

```
deploy/tofu/      OpenTofu — a Proxmox VM (clones a cloud-init template; cloud-init installs Docker)
                  + optionally a Cloudflare R2 bucket (not needed — pii-svc is stateless).
                  VM defaults: 4 vCPU / 8 GB / 40 GB (drop to 2/4 if you run PII_NER=false).
deploy/ansible/   Ansible  — installs Docker (fallback), syncs docker-compose.yml + Dockerfile +
                  the Rust workspace, renders .env from vaulted vars, `docker compose up -d --build`,
                  waits for /healthz.
```

`tofu` outputs the VM IP and a ready-to-paste Ansible inventory line; `ansible` takes it from there.

## 1. OpenTofu — the VM

```bash
cd deploy/tofu
cp terraform.tfvars.example terraform.tfvars     # Proxmox endpoint+token, node, template id, ssh key, ...
tofu init && tofu apply
tofu output ansible_inventory_line               # -> "pii-svc ansible_host=<ip> ansible_user=debian"
```

Caveats are the same as in `databend-deploy/deploy/README.md`: the `bpg/proxmox` resource schema
(cpu/disk/`initialization` blocks, the "Snippets"-content datastore needed for the cloud-init
user-data) shifts between provider minor versions and may differ from your
`tascloud-infra/_template/` conventions — pin the provider version (`bpg/proxmox ~> 0.66`,
`cloudflare ~> 4.40`) and `tofu plan` before `apply`. The VM needs outbound internet (cloud-init
pulls Docker; the build pulls crates; first run pulls the GLiNER model). `qemu-guest-agent` must be
in the template for the IP outputs to populate. The R2 bucket is purely for parity with the sibling
repos — leave `create_r2_bucket = false`.

To slot this into `tascloud-infra` instead of running it standalone, wrap it with a `terragrunt.hcl`
that sets the `inputs` and a remote backend.

## 2. Ansible — install + run

```bash
cd deploy/ansible
ansible-galaxy collection install -r requirements.yml
cp inventory.ini.example inventory.ini           # or paste the tofu output
cp group_vars/all.yml.example group_vars/all.yml
ansible-vault encrypt group_vars/all.yml         # PII_SVC_TOKEN, HF_TOKEN
ansible-playbook playbook.yml --ask-vault-pass   # set pii_ner: false in group_vars for a regex-only run
```

What it does on the host (default `/opt/pii-svc`):
- ensures Docker + the `docker compose` plugin (the install task is a fallback — cloud-init/`tofu`
  already did it),
- copies `docker-compose.yml`, `Dockerfile`, `Cargo.toml`, and `crates/` from this repo,
- **renders** `.env` (image tag, `PII_MODEL_ID`, `PII_NER`, `PII_SVC_TOKEN`, `HF_TOKEN`,
  `PII_SVC_PORT`) from `group_vars`,
- `docker compose up -d` with `build: policy` (builds the image from source on first run; pulls the
  GLiNER model on first request unless `PII_NER=false`),
- waits for `http://127.0.0.1:${PII_SVC_PORT:-7780}/healthz`.

Changes to the compose file / Dockerfile / sources / `.env` trigger a `docker compose restart` via
the `bounce pii-svc` handler.

Then point pademelon at it (`PADEMELON_PII_ENDPOINT=http://<host>:7780/redact`, plus
`PADEMELON_PII_TOKEN` if you set one) — see `../README.md`. Note the compose binds to `127.0.0.1`
on the VM, so reach it from the VM itself or via an SSH tunnel / a reverse proxy you add (widen the
port binding + put TLS in front before exposing).

## What's gitignored here

`terraform.tfvars`, `*.tfstate*`, `.terraform/`, `deploy/ansible/inventory.ini`,
`deploy/ansible/group_vars/all.yml`, `.ansible/` — see `../.gitignore`. Keep state and the vault
password out of the repo.
