#!/usr/bin/env python3
"""
Fine-tune SmolLM2-135M-Instruct on PIIBench NER instruction data.

Usage:
  python scripts/finetune_ner.py
  python scripts/finetune_ner.py --max-steps 100    # smoke-test
  python scripts/finetune_ner.py --epochs 1 --lr 1e-4

Input:  ~/Workspace/pii-bench/data/ner_train.jsonl
        ~/Workspace/pii-bench/data/ner_val.jsonl
Output: ~/Workspace/pii-svc/models/smollm2-pii-merged/
        (merged .safetensors ready for `song adapt`)
"""

import argparse
import json
from pathlib import Path

import torch
from datasets import Dataset
from peft import LoraConfig, get_peft_model
from transformers import (
    AutoModelForCausalLM,
    AutoTokenizer,
)
from trl import SFTConfig, SFTTrainer

DATA_DIR   = Path.home() / "Workspace/pii-bench/data"
MODEL_ID   = "HuggingFaceTB/SmolLM2-135M-Instruct"
OUTPUT_DIR = Path(__file__).parent.parent / "models/smollm2-pii"
MERGED_DIR = Path(__file__).parent.parent / "models/smollm2-pii-merged"


def load_jsonl(path: Path) -> Dataset:
    rows = []
    with open(path) as f:
        for line in f:
            rows.append(json.loads(line))
    return Dataset.from_list(rows)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--epochs",    type=int,   default=3)
    ap.add_argument("--lr",        type=float, default=2e-4)
    ap.add_argument("--batch",     type=int,   default=16)
    ap.add_argument("--max-steps", type=int,   default=-1,
                    help="Override epochs (smoke-test: 100)")
    ap.add_argument("--lora-r",    type=int,   default=8)
    args = ap.parse_args()

    print(f"Model : {MODEL_ID}")
    print(f"Data  : {DATA_DIR}")
    print(f"Out   : {MERGED_DIR}")
    print()

    train_ds = load_jsonl(DATA_DIR / "ner_train.jsonl")
    val_ds   = load_jsonl(DATA_DIR / "ner_val.jsonl")
    print(f"Train : {len(train_ds):,} rows")
    print(f"Val   : {len(val_ds):,} rows")

    tokenizer = AutoTokenizer.from_pretrained(MODEL_ID)
    if tokenizer.pad_token is None:
        tokenizer.pad_token = tokenizer.eos_token

    use_gpu = torch.cuda.is_available()
    dtype = torch.bfloat16 if use_gpu else torch.float32
    model = AutoModelForCausalLM.from_pretrained(
        MODEL_ID,
        dtype=dtype,
        low_cpu_mem_usage=True,
    )
    print(f"Device: {'GPU (' + torch.cuda.get_device_name(0) + ')' if use_gpu else 'CPU'}")

    lora_cfg = LoraConfig(
        r=args.lora_r,
        lora_alpha=args.lora_r * 2,
        target_modules=["q_proj", "v_proj"],
        lora_dropout=0.05,
        bias="none",
        task_type="CAUSAL_LM",
    )
    model = get_peft_model(model, lora_cfg)
    model.print_trainable_parameters()

    training_args = SFTConfig(
        output_dir=str(OUTPUT_DIR),
        num_train_epochs=args.epochs,
        max_steps=args.max_steps,
        per_device_train_batch_size=args.batch,
        per_device_eval_batch_size=args.batch,
        gradient_checkpointing=True,
        gradient_accumulation_steps=4,
        learning_rate=args.lr,
        lr_scheduler_type="cosine",
        warmup_steps=100,
        fp16=False,
        bf16=use_gpu,
        logging_steps=50,
        eval_strategy="steps",
        eval_steps=500,
        save_strategy="steps",
        save_steps=500,
        save_total_limit=2,
        load_best_model_at_end=True,
        metric_for_best_model="eval_loss",
        report_to="none",
        dataloader_num_workers=0,
        dataset_text_field="text",
        max_length=640,  # prompt (~128) + completion (~512)
        packing=False,
    )

    trainer = SFTTrainer(
        model=model,
        args=training_args,
        train_dataset=train_ds,
        eval_dataset=val_ds,
        processing_class=tokenizer,
    )

    print("\nStarting training...")
    trainer.train()

    print(f"\nMerging LoRA weights → {MERGED_DIR}")
    MERGED_DIR.mkdir(parents=True, exist_ok=True)
    merged = trainer.model.merge_and_unload()
    merged.save_pretrained(str(MERGED_DIR))
    tokenizer.save_pretrained(str(MERGED_DIR))

    print("\nDone. Next step:")
    print(f"  bash scripts/export_to_song.sh")


if __name__ == "__main__":
    main()
