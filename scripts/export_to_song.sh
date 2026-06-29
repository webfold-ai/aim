#!/usr/bin/env bash
# Export a fine-tuned (or base) SmolLM2 model to the song BF16 blob used by pii-core.
#
# USAGE:
#   bash scripts/export_to_song.sh <model_dir> [blob_prefix]
#
# EXAMPLE (after finetune_ner.py):
#   bash scripts/export_to_song.sh models/smollm2-pii-merged work/smollm2-pii
#
# What it does:
#   1. song emit model.safetensors <prefix> 8 4
#      → /tmp/song_emit.blob  (BF16, MATCH with Lean oracle)
#      → /tmp/qfwd.layout     (offsets into the blob, NQ=0)
#   2. Copies blob to ~/Workspace/song/<blob_prefix>.blob (permanent)
#   3. Copies layout to crates/pii-core/csrc/song/qfwd.layout
#   4. Rebuilds pii-svc with song-ner feature
#
# The qfwd_lib.c static C template is MODEL-AGNOSTIC; no need to regenerate it.

set -euo pipefail

REPO_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
SONG_DIR="$HOME/Workspace/song"
SONG="$SONG_DIR/.lake/build/bin/song"
CSRC="$REPO_DIR/crates/pii-core/csrc/song"

MODEL_DIR="$(realpath "${1:-$REPO_DIR/models/smollm2-pii-merged}")"
BLOB_PFX="${2:-work/smollm2-pii}"
SAFETENSORS="$MODEL_DIR/model.safetensors"

if [[ ! -f "$SAFETENSORS" ]]; then
    echo "ERROR: model not found: $SAFETENSORS"
    echo "       Run: python scripts/finetune_ner.py"
    exit 1
fi

if [[ ! -x "$SONG" ]]; then
    echo "ERROR: song binary not found at $SONG"
    echo "       Run: cd $SONG_DIR && lake build"
    exit 1
fi

BLOB_OUT="$SONG_DIR/$BLOB_PFX.blob"
LAYOUT_OUT="$CSRC/qfwd.layout"

echo "==> song emit (BF16 path — MATCH with Lean oracle)"
echo "    safetensors: $SAFETENSORS"
echo "    prefix:      $SONG_DIR/$BLOB_PFX"
cd "$SONG_DIR"
"$SONG" emit "$SAFETENSORS" "$BLOB_PFX" 8 4

echo ""
echo "==> Copying blob and layout"
cp /tmp/song_emit.blob "$BLOB_OUT"
cp /tmp/qfwd.layout    "$LAYOUT_OUT"
echo "    blob   → $BLOB_OUT ($(du -sh "$BLOB_OUT" | cut -f1))"
echo "    layout → $LAYOUT_OUT"

echo ""
echo "==> cargo build (song-ner feature)"
cd "$REPO_DIR"
cargo build -p pii-svc --features pii-core/song-ner

echo ""
echo "Done. Test with:"
echo "  PII_NER_BACKEND=song \\"
echo "  PII_SONG_MODEL=$BLOB_OUT \\"
echo "  PII_SONG_LAYOUT=$LAYOUT_OUT \\"
echo "  PII_SONG_TOKENIZER=$MODEL_DIR/tokenizer.json \\"
echo "  cargo run -p pii-svc --example ner_smoke --features pii-core/song-ner"
echo ""
echo "Benchmark (after smoke test passes):"
echo "  PII_NER_BACKEND=song \\"
echo "  PII_SONG_MODEL=$BLOB_OUT \\"
echo "  PII_SONG_LAYOUT=$LAYOUT_OUT \\"
echo "  PII_SONG_TOKENIZER=$MODEL_DIR/tokenizer.json \\"
echo "  cargo run -p pii-svc --example piibench --features pii-core/song-ner -- --ner"
