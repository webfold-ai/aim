# pii-svc Helm chart

Highly-available Kubernetes deployment of [`pii-svc`](https://github.com/sanguinehost/pii-svc) —
the sovereign Rust PII detection & redaction service — exposed through the
**Kubernetes Gateway API** (an `HTTPRoute`), with horizontal autoscaling, a
PodDisruptionBudget, soft pod-anti-affinity, and hardened pod-security defaults.

## What it deploys

| Resource | When | Notes |
|---|---|---|
| `Deployment` | always | RO root FS, non-root (uid 10001), startup/liveness/readiness probes, soft anti-affinity |
| `Service` (ClusterIP) | always | port `7780`, target port `http` |
| `ConfigMap` | always | the `PII_*` detection config |
| `ServiceAccount` | `serviceAccount.create` | token automount off |
| `PodDisruptionBudget` | `pdb.enabled` (default on) | survives node drains |
| `HorizontalPodAutoscaler` | `autoscaling.enabled` | CPU target; replaces static `replicaCount` |
| `Secret` | `auth.token`/`hfToken` set & no `existingSecret` | `PII_SVC_TOKEN`, `HF_TOKEN` |
| `HTTPRoute` (Gateway API) | `gateway.enabled` | the intended north–south edge |
| `Gateway` | `gateway.enabled` & `gateway.create` | optional; most clusters share one |
| `Ingress` | `ingress.enabled` | classic alternative to Gateway API |
| `NetworkPolicy` | `networkPolicy.enabled` | ingress (and optional egress) restriction |
| `PersistentVolumeClaim` | `config.ner.enabled` & `modelCache.type=pvc` | shared model cache |

## Prerequisites

- Kubernetes ≥ 1.25.
- For the default edge: the **Gateway API** CRDs installed and a controller
  (Envoy Gateway, Istio, Cilium, NGINX Gateway Fabric, …) with a `GatewayClass`.
  No Gateway API? Use `ingress.enabled=true` instead.
- For autoscaling: `metrics-server`.

## Quick start

```bash
# Deterministic tier (regex + checksum + intl IDs + secrets) — fast, offline, HA.
helm install pii-svc charts/pii-svc \
  --namespace pii --create-namespace \
  --set auth.token="$(openssl rand -hex 32)"
```

Expose it through an **existing** cluster Gateway:

```bash
helm upgrade --install pii-svc charts/pii-svc -n pii \
  --set auth.token="$(openssl rand -hex 32)" \
  --set gateway.enabled=true \
  --set gateway.parentRefs[0].name=public-gateway \
  --set gateway.parentRefs[0].namespace=gateway-system \
  --set 'gateway.hostnames[0]=pii.example.com'
```

…or let the chart **create** a Gateway too:

```bash
helm upgrade --install pii-svc charts/pii-svc -n pii \
  --set gateway.enabled=true \
  --set gateway.create=true \
  --set gateway.gatewayClassName=envoy \
  --set 'gateway.hostnames[0]=pii.example.com'
```

## High availability

- **Stateless** request path → scale horizontally with no coordination. `replicaCount: 2`
  by default; turn on `autoscaling.enabled` for an HPA (it then owns the replica count).
- **PodDisruptionBudget** (`minAvailable: 1`) keeps an instance serving through
  node drains and rolling upgrades.
- **Soft pod-anti-affinity** spreads replicas across nodes; set
  `topologySpreadConstraints` for zone spread.
- **Zero-downtime rollouts** (`maxUnavailable: 0`, `maxSurge: 1`).

## NER (the GLiNER model) and cold starts

NER is **off by default** — the deterministic tier needs no model, starts fast,
and is fully offline (best fit for autoscaling/HA). The model loads
*synchronously at startup*, so when you enable NER the **startup probe** budget
(`probes.startup.failureThreshold × periodSeconds`, default 5 min) must cover the
first-boot model download. Options:

| Strategy | How | Trade-off |
|---|---|---|
| Deterministic only (default) | `config.ner.enabled=false` | fastest, offline; no contextual NER |
| Per-pod download | `config.ner.enabled=true`, `modelCache.type=emptyDir` | simple; needs HF egress; slow scale-up |
| Shared cache | `modelCache.type=pvc` (RWX storage) | one download; needs ReadWriteMany |
| Baked image | build the model into a custom image, set `image.repository`/`tag` | fast cold starts, no egress; larger image |

## Security

- Non-root (uid 10001), `readOnlyRootFilesystem`, all caps dropped,
  `allowPrivilegeEscalation: false`, `seccompProfile: RuntimeDefault`.
- Set `auth.token` (or `existingSecret`) to require `Authorization: Bearer` on
  `/redact` — **the endpoint is open if unset**.
- Optional `networkPolicy.enabled` to restrict ingress (and egress).

## Observability

The service emits OpenTelemetry **traces** (set `otel.endpoint`). There is **no
Prometheus `/metrics`** endpoint yet, so the chart ships no `ServiceMonitor`.

## Key values

See [`values.yaml`](values.yaml) for the full, commented set. Most-used:
`replicaCount`, `image.*`, `auth.token`, `config.ner.enabled`, `config.resonance.enabled`,
`gateway.*`, `ingress.*`, `autoscaling.*`, `pdb.*`, `resources`, `modelCache.*`.

## Uninstall

```bash
helm uninstall pii-svc -n pii
```
