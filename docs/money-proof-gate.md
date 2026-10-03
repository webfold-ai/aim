# money-proof-gate

One command builds the three money-core Lean proof bundles and exits non-zero if any is red.

```
scripts/money-proof-gate.sh            # exit 0 = green, 1 = red; per-run clones under .proof-gate-work/run.*
GATE_STRICT_SORRY=1 scripts/money-proof-gate.sh   # any `sorry` is fatal
```

Local override example (build committed branches of local worktrees; never the dirty shared checkouts):

```
FORMANCE_VERIFY_SRC=<repo path or URL> FORMANCE_VERIFY_REF=origin/<branch> \
METEROID_SRC=...  METEROID_REF=origin/<branch>  TELOS_VERIFY_SRC=... TELOS_VERIFY_REF=origin/<branch> \
scripts/money-proof-gate.sh
```

What it enforces: `lake build` exit 0 per bundle; no more `sorry` than `scripts/money-proof-gate.sorry-baseline`;
no absolute-path Lake dependency; every git Lake dependency pinned to a 40-hex SHA; telos-verify's song pin equals `SONG_REV`.
Builds happen in fresh clones with their own `.lake` cache, so concurrent runs and dirty shared checkouts cannot interfere.

## Known limits (stated plainly)
- `lake build` exits 0 with warnings on `sorry`. telos-verify `Numscript.lean` has 4 (lines 127, 136, 158, 187:
  `evaluate_eq_foldl`, `evaluate_eq_foldl_ok`, `send_safe_list`, `set_tx_meta_deterministic`).
  The README claim "no sorry" is false for that file. The baseline pins 4; the gate is RED if the count grows.
- formance-verify and meteroid/proof still say `require song from "../../song"` (relative, unpinned). The gate supplies a pinned
  sibling `song` clone; those repos are not reproducible standalone off this layout.
- Lake workspaces are not unified: formance-verify, meteroid/proof, telos-verify and song all pin v4.30.0-rc2; intent-proofs pins v4.31.0 (not touched).
- song main moved `Song/Foundation` under `lean/Song/kernel/`; the proofs stand on rev a663fc0 (a feature-branch commit, `clay/margin-ab-claims`) — keep that branch alive or re-home the pin.

## Theorem → production code path
| Theorem (file) | Protects | Production code path |
|---|---|---|
| `applyGuarded_nonneg`, `settlement_order_free`, `settle_eq_song_spine` (formance-verify `WalletBalance.lean:73,83,109`) | numscript `send`, guarded (balance never negative; settlement order irrelevant) | Formance ledger Numscript `send` (external Go service; the guard = overdraft check). Local Rust caller: ptyktos-api `total_credits()` → FormanceClient — NEEDS VERIFICATION of exact path |
| `check_then_debit_can_go_negative`, `race_negative_balance_general` (`:134,:248`) | the *unguarded* check-then-debit TOCTOU: a negative-result proof, i.e. why the guard must be inside the ledger txn | any `if balance>=x { debit }` outside one ledger transaction (wallet/portal credit routes — out of scope here) |
| `send_safe`, `send_safe_list`, `evaluate_eq_foldl`, `save_no_overflow`, `fail_aborts` (telos-verify `Numscript.lean:148,158,127,221,205`) | numscript `send` semantics inside telos | telos Numscript evaluation — NEEDS VERIFICATION of the Rust counterpart; `send_safe_list`/`evaluate_eq_foldl` are the `sorry` ones |
| `forbid_overrides_permit`, `permitOnly_absorbs`, `all_permits_allows`, `combine_eq_foldl` (telos-verify `PolicyCombinators.lean:70-156`) | Cedar permit/forbid combination | `telos-policy/src/engine.rs:205` `PolicyEngine::authorize`, `:446` `authorize_tool_call` (Cedar layer) |
| `any_rule_allows`, `no_match_is_default`, `foldl_true_absorbs` (`:193-220`) | OPA rule combination | same `authorize` control flow (OPA layer) |
| `evaluateFirst` first-match hit policy (`:235+`) | GoRules/JDM decision tables | `telos-policy/src/spend_bands.jdm.json`, `unlimited.jdm.json` via zen-engine, `engine.rs:68-77` |
| `aligned_branch_can_escape_unit_interval`, `misaligned_branch_clamps_out_of_range_factor`, `prorated_product_never_exceeds_full_period_product` (meteroid `Proration.lean:95,100,117`) | Meteroid proration | `meteroid-store/src/services/subscriptions/proration.rs` (`component_proration_factor`, BUGS.md #4/#15) |
| `tiered_price_ignores_block_size` (`TierPricing.lean:78`) — **proved by rfl, a real pricing bug** | Meteroid tiered/volume pricing | `meteroid-store/src/services/invoice_lines/fees.rs:117-124,160-167` (`_block_size` never read) |
| `roundHalfAwayFromZero_bound`, `f64_pipeline_bound` (`FloatError.lean:135,340`); `TaxRounding.lean` has only `decide` examples (`:56-65`), no theorem | tax rounding | `meteroid-tax/src/shared.rs:85-313` (`round_dp_with_strategy(0, MidpointAwayFromZero)`; f64→Decimal seam `:248,277`) |
| `usd_to_jpy_exponent_mismatch` (`CurrencyConversion.lean:79`) | currency conversion | `repositories/customer_balance.rs` `convert_currency` |
| `newAmountDue_nonneg`, `exists_live_iff_amount_due_zero` (`InvoiceAmountDue.lean:68,119`) | invoice amount-due floor | invoice settlement in meteroid-store |
