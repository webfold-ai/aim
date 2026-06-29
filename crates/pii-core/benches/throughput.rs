use criterion::{criterion_group, criterion_main, Criterion, Throughput};
use pii_core::{resonance, Engine, PassConfig};

// ── Benchmark inputs ────────────────────────────────────────────────────────────────────────────

const MIXED_1KB: &str = "\
The quick brown fox jumps over the lazy dog near the old house at 42 Main Street. \
Contact jane.doe@acmecorp.com.au or call 0412 345 678 for more information. \
The account TFN 123 456 782 and ABN 51 824 753 556 are on file. \
The customer Visa card 4111 1111 1111 1111 was processed on 2024-03-15. \
SSN 219-09-9999 is registered in the system. NHS 401 023 2137 confirmed. \
Transfer to GB82 WEST 1234 5698 7654 32 completed. Token: ghp_AAAAAAAAAAAAAAAAAAAAAAAAAAAAAA00.";

const CLEAN_1KB: &str = "\
The quick brown fox jumps over the lazy dog while the children play in the garden near the old house. \
Our team reviewed the request last week and the operator recorded the following information for the file \
before the change was applied across the regional offices that handle customer accounts every day. \
She walked along the river at sunrise and watched the light spread over the water and the distant hills. \
The company published its quarterly results and the board discussed the budget for the coming year. \
Please confirm your address and phone number so that we can update the records and send the invoice. \
History shows that great cities rise and fall, and the people who live in them carry their stories forward.";

const WITH_SECRET_1KB: &str = "\
The server processed the request and returned status 200 OK at 14:32:07 UTC. \
Connection established from 192.168.1.42 to db.internal on port 5432. \
The operator token zztok-9Qf2KpW7xN4mB1vR3tY6bH1cQ was rotated after the audit. \
All other configuration values were confirmed as expected by the monitoring system. \
The batch job completed in 3.2 seconds across the twelve regional processing nodes. \
Logs were archived to the long-term retention bucket under the standard naming convention.";

fn make_10kb(base: &str) -> String {
    let mut s = String::with_capacity(10 * 1024 + base.len());
    while s.len() < 10 * 1024 {
        s.push_str(base);
        s.push('\n');
    }
    s
}

fn make_100kb(base: &str) -> String {
    let mut s = String::with_capacity(100 * 1024 + base.len());
    while s.len() < 100 * 1024 {
        s.push_str(base);
        s.push('\n');
    }
    s
}

// ── Benchmark functions ──────────────────────────────────────────────────────────────────────────

fn bench_detect(c: &mut Criterion) {
    let engine_regex = Engine::new(
        PassConfig { regex: true, ner: false, identity: false, resonance: false },
        None,
        None,
    );
    let text_10kb = make_10kb(MIXED_1KB);
    let text_100kb = make_100kb(MIXED_1KB);

    let mut grp = c.benchmark_group("detect_scan");

    grp.throughput(Throughput::Bytes(MIXED_1KB.len() as u64));
    grp.bench_function("1kb_mixed_pii", |b| {
        b.iter(|| engine_regex.redact(MIXED_1KB))
    });

    grp.throughput(Throughput::Bytes(text_10kb.len() as u64));
    grp.bench_function("10kb_mixed_pii", |b| {
        b.iter(|| engine_regex.redact(&text_10kb))
    });

    grp.throughput(Throughput::Bytes(text_100kb.len() as u64));
    grp.bench_function("100kb_mixed_pii", |b| {
        b.iter(|| engine_regex.redact(&text_100kb))
    });

    grp.throughput(Throughput::Bytes(CLEAN_1KB.len() as u64));
    grp.bench_function("1kb_clean_prose", |b| {
        b.iter(|| engine_regex.redact(CLEAN_1KB))
    });

    grp.finish();
}

fn bench_resonance(c: &mut Criterion) {
    // Build the resonance model once outside the benchmark loop (the streaming law).
    let model = resonance::Model::build(CLEAN_1KB.as_bytes());
    let text_10kb = make_10kb(WITH_SECRET_1KB);

    let mut grp = c.benchmark_group("resonance_scan");

    grp.throughput(Throughput::Bytes(WITH_SECRET_1KB.len() as u64));
    grp.bench_function("1kb_with_secret", |b| {
        b.iter(|| resonance::scan_with(&model, WITH_SECRET_1KB))
    });

    grp.throughput(Throughput::Bytes(CLEAN_1KB.len() as u64));
    grp.bench_function("1kb_clean_prose", |b| {
        b.iter(|| resonance::scan_with(&model, CLEAN_1KB))
    });

    grp.throughput(Throughput::Bytes(text_10kb.len() as u64));
    grp.bench_function("10kb_with_secrets", |b| {
        b.iter(|| resonance::scan_with(&model, &text_10kb))
    });

    grp.finish();
}

fn bench_engine_redact(c: &mut Criterion) {
    let engine = Engine::new(
        PassConfig { regex: true, ner: false, identity: false, resonance: false },
        None,
        None,
    );

    let mut grp = c.benchmark_group("engine_redact");

    grp.throughput(Throughput::Bytes(MIXED_1KB.len() as u64));
    grp.bench_function("regex_only_1kb", |b| {
        b.iter(|| engine.redact(MIXED_1KB))
    });

    grp.finish();
}

criterion_group!(benches, bench_detect, bench_resonance, bench_engine_redact);
criterion_main!(benches);
