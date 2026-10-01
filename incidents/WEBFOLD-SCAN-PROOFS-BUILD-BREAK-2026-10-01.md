# ScanProofs.lean build break (pre-existing, 2026-10-01)

**Severity:** high — the webfold scan kernel's formal proof corpus does not build.

**Status:** This was broken BEFORE wave 2. The lakefile at HEAD
(`proof/lakefile.lean`) references `\`ScanMath` but aeneas auto-names
the extracted file `ScanAlgebra.lean` (matching the crate name
`scan_algebra`). The import in `ScanProofs.lean` references the
non-existent `ScanMath`.

**Why this is hard to fix:** the existing 30+ scan proofs were written
for a hand-written Lean model (or an older aeneas output). The current
aeneas translation wraps every function in a `Result`-monad, so the
proofs' `unfold ... ; simp` patterns no longer work. Each proof needs
the unwinding pattern:
```lean
unfold foo
simp only [foo.Insts...]
rw [bind_pure, ...]
exact ⟨fun h => h, fun h => h⟩
```

**Not in scope for wave 2.** This is a separate PR (and likely 1-2
days of careful work to land all 30+ proofs cleanly).

**Workaround:** `lake build CaretakersHMAC CaretakerProofs WebfoldMath
WebfoldProofs` builds green — only `ScanProofs` fails. The
`ptyktos-governance-check` doesn't include scan-kernel compilation
because it lives outside `crates/sangdb-bench/`.

**Filed:** 2026-10-01 against the webfold repo (separate from the
wave-2 caretakers work).
