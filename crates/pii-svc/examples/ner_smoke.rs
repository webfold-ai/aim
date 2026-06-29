//! Smoke test: run song NER on one sentence and print the raw generated output.
//! cargo run -p pii-svc --example ner_smoke --features pii-core/song-ner

use pii_core::Engine;

fn main() {
    let engine = Engine::from_env();
    if !engine.ner_song_active() {
        eprintln!("song NER backend not active — check PII_NER_BACKEND / PII_SONG_MODEL / PII_SONG_LAYOUT / PII_SONG_TOKENIZER");
        std::process::exit(1);
    }

    let samples = [
        "Contact Alice Johnson at alice.johnson@acme.com or 415-555-0192.",
        "Please send the invoice to Bob Smith, 42 Elm Street, Austin TX 78701.",
        "The account belongs to Sarah Connor at Cyberdyne Systems.",
    ];

    for text in &samples {
        println!("INPUT:  {text}");
        let resp = engine.redact(text);
        println!("FINDS:  {:?}", resp.findings.iter().map(|f| (&f.entity_type, &text[f.start..f.end])).collect::<Vec<_>>());
        println!();
    }
}
