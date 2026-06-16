//! Maud templates for the operator console.

use aim_core::{DelegationStep, Jwks, Realm};
use maud::{html, Markup, DOCTYPE};

/// Which nav item is currently active.
#[derive(Clone, Copy)]
pub enum Page {
    Dashboard,
    Inspect,
    Playground,
    Keys,
    Config,
}

impl Page {
    const fn title(self) -> &'static str {
        match self {
            Self::Dashboard => "Dashboard",
            Self::Inspect => "Inspect token",
            Self::Playground => "Token playground",
            Self::Keys => "Keys",
            Self::Config => "Config",
        }
    }
}

/// Common chrome — applied to every page that isn't a fragment.
pub fn page(active: Page, body: Markup) -> Markup {
    html! {
        (DOCTYPE)
        html lang="en" {
            head {
                meta charset="utf-8";
                meta name="viewport" content="width=device-width,initial-scale=1";
                title { "AIM — " (active.title()) }
                link rel="stylesheet" href="/admin/_static/style.css";
            }
            body {
                .layout {
                    nav.side {
                        h1 { "AIM Console" }
                        ul {
                            (nav_item(active, Page::Dashboard, "/admin", "Dashboard"))
                            (nav_item(active, Page::Inspect, "/admin/inspect", "Inspect"))
                            (nav_item(active, Page::Playground, "/admin/playground", "Playground"))
                            (nav_item(active, Page::Keys, "/admin/keys", "Keys"))
                            (nav_item(active, Page::Config, "/admin/config", "Config"))
                        }
                    }
                    main {
                        h2 { (active.title()) }
                        (body)
                    }
                }
                script src="/admin/_static/console.js" {}
            }
        }
    }
}

fn nav_item(current: Page, target: Page, href: &str, label: &str) -> Markup {
    let same = matches!(
        (current, target),
        (Page::Dashboard, Page::Dashboard)
            | (Page::Inspect, Page::Inspect)
            | (Page::Playground, Page::Playground)
            | (Page::Keys, Page::Keys)
            | (Page::Config, Page::Config)
    );
    html! {
        li { a href=(href) class=@if same { "active" } @else { "" } { (label) } }
    }
}

/// Dashboard.
pub fn dashboard(d: &DashboardData) -> Markup {
    html! {
        .grid-2 {
            .card {
                h3 { "Key store" }
                .row { .k { "Active kid" } .v { (d.active_kid) } }
                .row { .k { "Keys served" } .v { (d.jwks.keys.len()) } }
                .row { .k { "Algorithm" } .v {
                    @if let Some(k) = d.jwks.keys.first() { (k.alg) } @else { "—" }
                } }
            }
            .card {
                h3 { "Broker policy" }
                .row { .k { "may_act backend" } .v {
                    (d.may_act_backend)
                    " "
                    @match d.may_act_backend.as_str() {
                        "SpiceDB (enforcing)" => span.badge.ok { "enforcing" },
                        _ => span.badge.warn { "dev-only" },
                    }
                } }
                .row { .k { "Idempotency backend" } .v { (d.idempotency_backend) } }
                .row { .k { "Issuer URL" } .v { (d.issuer_url) } }
                .row { .k { "OAuth rate limit" } .v { (d.oauth_rate_per_min) " /min/IP" } }
            }
        }
        .card {
            h3 { "Trusted issuers" }
            @if d.trusted_issuers.is_empty() {
                p.muted { "No additional issuers configured — broker accepts only AIM-issued tokens." }
            } @else {
                table {
                    @for (url, realm) in &d.trusted_issuers {
                        tr { td { code { (url) } } td { span.badge.ok { (format!("{realm:?}")) } } }
                    }
                }
            }
        }
        .card {
            h3 { "Audience → realm" }
            @if d.audience_realms.is_empty() {
                p.muted { "No audience is realm-mapped — cross-realm gate is inert." }
            } @else {
                table {
                    @for (aud, realm) in &d.audience_realms {
                        tr { td { code { (aud) } } td { span.badge.ok { (format!("{realm:?}")) } } }
                    }
                }
            }
        }
    }
}

/// Inspect page (form).
pub fn inspect_form_view(initial_token: Option<&str>) -> Markup {
    html! {
        .card {
            p.muted { "Paste a JWT to see its header, claims, and delegation chain. The token is decoded only — signature verification is exposed under the Playground's Verify tab." }
            form method="post" action="/admin/inspect" {
                label for="token" { "Token" }
                textarea name="token" id="token" placeholder="eyJhbGciOiJFUzI1NiJ9.…" {
                    @if let Some(t) = initial_token { (t) }
                }
                p style="margin-top:12px" { button type="submit" { "Decode" } }
            }
        }
    }
}

/// Inspect page (decoded view).
pub fn inspect_result(view: &DecodedToken) -> Markup {
    html! {
        .card {
            h3 { "Header" }
            pre { (serde_json::to_string_pretty(&view.header).unwrap_or_default()) }
            h3 { "Claims" }
            pre { (serde_json::to_string_pretty(&view.claims).unwrap_or_default()) }
            h3 { "Delegation chain" }
            @if view.chain.is_empty() {
                p.muted { "No `act` chain — this is a plain token (subject only)." }
            } @else {
                .chain {
                    @for (i, step) in view.chain.iter().enumerate() {
                        .step {
                            .n { (i + 1) }
                            div {
                                .id { (step.principal_id) }
                                .realm { (format!("{:?}", step.realm)) " · iat=" (step.issued_at_unix) }
                            }
                            div {
                                @if i + 1 == view.chain.len() {
                                    span.badge.ok { "current" }
                                } @else {
                                    span.badge.warn { "delegating" }
                                }
                            }
                        }
                    }
                }
            }
        }
        p { a href="/admin/inspect" { "← decode another" } }
    }
}

/// Inspect error (decode failed).
pub fn inspect_error(msg: &str) -> Markup {
    html! {
        div.notice.err { (msg) }
        (inspect_form_view(None))
    }
}

/// Playground — three forms (mint, exchange, verify), each posts via
/// fetch and swaps its rendered fragment into its sibling output div.
pub fn playground() -> Markup {
    html! {
        .notice.info {
            "Each form below posts to the underlying JSON route via fetch and renders the response in-place. "
            "Useful for: smoke-testing an issuer config, prepping a delegation chain demo, "
            "or verifying an externally-issued token round-trips through AIM."
        }
        .grid-2 {
            .card {
                h3 { "Mint agent token" }
                form action="/admin/playground/mint" method="post" data-target="#mint-out" {
                    label { "Agent id (SPIFFE URI)" }
                    input type="text" name="agent_id" value="spiffe://example.org/agent/demo" required;
                    label { "Audience" }
                    input type="text" name="aud" value="https://gateway.example" required;
                    label { "Scope (optional)" }
                    input type="text" name="scope" value="hosting.read";
                    label { "TTL (seconds)" }
                    input type="number" name="ttl_secs" value="300" min="1" max="300";
                    label { "X-Caller-Id" }
                    input type="text" name="caller_id" value="operator:console" required;
                    p style="margin-top:12px" { button type="submit" { "Mint" } }
                }
                #mint-out {}
            }
            .card {
                h3 { "Verify token" }
                form action="/admin/playground/verify" method="post" data-target="#verify-out" {
                    label { "Token" }
                    textarea name="token" placeholder="eyJ…" required {}
                    label { "Expected audience" }
                    input type="text" name="expected_audience" placeholder="https://gateway.example" required;
                    p style="margin-top:12px" { button type="submit" { "Verify" } }
                }
                #verify-out {}
            }
        }
        .card {
            h3 { "Exchange (RFC 8693)" }
            form action="/admin/playground/exchange" method="post" data-target="#exchange-out" {
                label { "Subject token" }
                textarea name="subject_token" placeholder="customer / operator / agent token" required {}
                label { "Actor token (required for agent-realm exchange)" }
                textarea name="actor_token" placeholder="agent self-assertion (optional)" {}
                label { "Audience" }
                input type="text" name="audience" placeholder="https://gateway.example" required;
                label { "Scope (optional, attenuates)" }
                input type="text" name="scope";
                label { "Idempotency-Key" }
                input type="text" name="idempotency_key" placeholder="op-…" required;
                p style="margin-top:12px" { button type="submit" { "Exchange" } }
            }
            #exchange-out {}
        }
    }
}

/// A fragment for any playground result — shared shape.
pub fn playground_result(label: &str, status: u16, body: &str) -> Markup {
    let class = if (200..300).contains(&status) {
        "notice info"
    } else {
        "notice err"
    };
    html! {
        div class=(class) { (label) " · HTTP " (status) }
        pre { (body) }
    }
}

/// Keys view.
pub fn keys_view(d: &KeysViewData) -> Markup {
    html! {
        .card {
            h3 { "Active key" }
            .row { .k { "kid" } .v { (d.active_kid) } }
            .row { .k { "Algorithm" } .v {
                @if let Some(k) = d.jwks.keys.first() { (k.alg) } @else { "—" }
            } }
            .row { .k { "Curve" } .v {
                @if let Some(k) = d.jwks.keys.first() { (k.crv) } @else { "—" }
            } }
        }
        .card {
            h3 { "JWKS (served at /.well-known/jwks.json)" }
            pre { (serde_json::to_string_pretty(&d.jwks).unwrap_or_default()) }
        }
        .card {
            h3 { "Rotation" }
            @if d.rotation_enabled {
                p { "Generates a new ES256 keypair and marks it active. The previous key remains in the JWKS during its rotation window so tokens minted under it still verify." }
                form action="/admin/keys/rotate" method="post" {
                    p { button type="submit" class="danger" { "Rotate now" } }
                }
            } @else {
                .notice.warn {
                    "Rotation via the console is disabled for this deployment. The active key is managed externally (e.g. by your infrastructure-as-code pipeline or secrets manager). "
                    "Run the deploy pipeline to rotate."
                }
            }
        }
    }
}

/// Keys rotation result.
pub fn keys_rotate_result(new_kid: &str) -> Markup {
    html! {
        div.notice.info { "New active key: " code { (new_kid) } }
        p { a href="/admin/keys" { "← back to keys" } }
    }
}

pub fn keys_rotate_error(msg: &str) -> Markup {
    html! {
        div.notice.err { (msg) }
        p { a href="/admin/keys" { "← back to keys" } }
    }
}

/// Config view (read-only — values are env-driven).
pub fn config_view(d: &ConfigViewData) -> Markup {
    html! {
        .notice.info {
            "Trusted issuers and audience-realm mappings are read from the process environment "
            "(" code { "AIM_TRUSTED_ISSUERS" } " / " code { "AIM_AUDIENCE_REALMS" } "). "
            "To change them, update the deploy environment and restart aim-server."
        }
        .card {
            h3 { "AIM_TRUSTED_ISSUERS" }
            @if d.trusted_issuers.is_empty() {
                p.muted { "(unset — broker only trusts AIM itself)" }
            } @else {
                table {
                    tr { th { "URL" } th { "Realm" } th { "Key path" } }
                    @for ti in &d.trusted_issuers {
                        tr {
                            td { code { (ti.url) } }
                            td { (format!("{:?}", ti.realm)) }
                            td { code { (ti.pubkey_path) } }
                        }
                    }
                }
            }
            h3 { "Canonical env string" }
            pre { (d.trusted_issuers_env_string) }
        }
        .card {
            h3 { "AIM_AUDIENCE_REALMS" }
            @if d.audience_realms.is_empty() {
                p.muted { "(unset — cross-realm gate is inert)" }
            } @else {
                table {
                    tr { th { "Audience" } th { "Realm" } }
                    @for ar in &d.audience_realms {
                        tr {
                            td { code { (ar.audience) } }
                            td { (format!("{:?}", ar.realm)) }
                        }
                    }
                }
            }
            h3 { "Canonical env string" }
            pre { (d.audience_realms_env_string) }
        }
    }
}

// ───────────────────────── data structs ────────────────────────────

pub struct DashboardData {
    pub active_kid: String,
    pub jwks: Jwks,
    pub issuer_url: String,
    pub may_act_backend: String,
    pub idempotency_backend: String,
    pub oauth_rate_per_min: u32,
    pub trusted_issuers: Vec<(String, Realm)>,
    pub audience_realms: Vec<(String, Realm)>,
}

pub struct KeysViewData {
    pub active_kid: String,
    pub jwks: Jwks,
    pub rotation_enabled: bool,
}

pub struct ConfigViewData {
    pub trusted_issuers: Vec<TrustedIssuerRow>,
    pub trusted_issuers_env_string: String,
    pub audience_realms: Vec<AudienceRealmRow>,
    pub audience_realms_env_string: String,
}

pub struct TrustedIssuerRow {
    pub url: String,
    pub realm: Realm,
    pub pubkey_path: String,
}

pub struct AudienceRealmRow {
    pub audience: String,
    pub realm: Realm,
}

pub struct DecodedToken {
    pub header: serde_json::Value,
    pub claims: serde_json::Value,
    pub chain: Vec<DelegationStep>,
}
