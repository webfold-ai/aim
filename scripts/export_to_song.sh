#!/usr/bin/env bash
# Export a fine-tuned SmolLM2 model to a mixed Q6+Q4 seed blob used by pii-core.
#
# USAGE:
#   bash scripts/export_to_song.sh <model_dir> [blob_prefix] [bits]
#
# EXAMPLE (after finetune_ner.py):
#   bash scripts/export_to_song.sh models/smollm2-pii-merged work/smollm2-pii 4
#
# What it does:
#   1. manifest_gen.py model_dir prefix.manifest
#      → 5-column manifest (name offset ne sh0 sh1 dtype) required by sealModel
#   2. song adapt model.safetensors prefix [bits]
#      → prefix.seed  (permanent mixed Q6+Q4 quantized seed, ~81 MB)
#   3. song emit model.safetensors prefix 2048 [bits] 8
#      → /tmp/song_emit.blob   (quantized blob; NQ > 0 with correct manifest)
#      → /tmp/qfwd.layout      (tensor offsets; NQ = number of quantized tensors)
#   4. Copies blob to ~/Workspace/song/<blob_prefix>.blob (permanent)
#   5. Copies layout to crates/pii-core/csrc/song/qfwd.layout
#   6. Rebuilds pii-svc with song-ner feature
#
# The qfwd_lib.c static C template is MODEL-AGNOSTIC; no need to regenerate it.
# At 8 P-cores, quantized blob runs at ~247 t/s vs ~195 t/s for BF16.

set -euo pipefail

REPO_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
SONG_DIR="$HOME/Workspace/song"
SONG="$SONG_DIR/.lake/build/bin/song"
MANIFEST_GEN="$SONG_DIR/scripts/manifest_gen.py"
CSRC="$REPO_DIR/crates/pii-core/csrc/song"

MODEL_DIR="$(realpath "${1:-$REPO_DIR/models/smollm2-pii-merged}")"
BLOB_PFX="${2:-work/smollm2-pii}"
BITS="${3:-4}"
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

MANIFEST="$SONG_DIR/$BLOB_PFX.manifest"
BLOB_OUT="$SONG_DIR/$BLOB_PFX.blob"
LAYOUT_OUT="$CSRC/qfwd.layout"

echo "==> manifest_gen.py (5-column manifest with sh0/sh1 for sealModel)"
python3 "$MANIFEST_GEN" "$MODEL_DIR" "$MANIFEST"

echo ""
echo "==> song adapt (mixed Q6+Q4 seal → permanent .seed)"
echo "    safetensors: $SAFETENSORS"
echo "    prefix:      $SONG_DIR/$BLOB_PFX"
echo "    bits:        $BITS"
cd "$SONG_DIR"
"$SONG" adapt "$SAFETENSORS" "$BLOB_PFX" "$BITS"
echo "    seed → $SONG_DIR/$BLOB_PFX.seed ($(du -sh "$SONG_DIR/$BLOB_PFX.seed" | cut -f1))"

echo ""
echo "==> song emit (quantized blob + layout from safetensors, bits=$BITS)"
"$SONG" emit "$SAFETENSORS" "$BLOB_PFX" 2048 "$BITS" 8

echo ""
echo "==> Copying blob and layout"
cp /tmp/song_emit.blob "$BLOB_OUT"
cp /tmp/qfwd.layout    "$LAYOUT_OUT"
echo "    blob   → $BLOB_OUT ($(du -sh "$BLOB_OUT" | cut -f1))"
echo "    layout → $LAYOUT_OUT"
echo "    NQ     = $(grep '^NQ' "$LAYOUT_OUT")"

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
