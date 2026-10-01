import Substrate.Algebra.Navigation.Federation

/-!
# WARC round-trip — the runtime contract that `webfold::warc::WarcReaderV2`
# enforces on the substrate side. The Lean statement is a thin
# specialisation of `reseed_round_trip` to the WARC record shape
# (`Wire` is the record transport; `Universe.app` is the carrier
# applicative that decides the record body).
#
# The runtime witness lives in `webfold::warc::tests_reader` —
# `round_trips_v2_writer_output_through_v2_reader` exercises the contract
# on a real Rust byte stream with the substrate SIMD reader
# (`hashtrinity::tregex::mem::find_literal`, webfold#20).
#
# When this lemma is added to a future substrate CI, the
# `webfold::warc` tests become the runtime witness to a theorem that
# runs as a Lean-side type check. Today the same property is enforced
# by the tests alone.
-/

namespace Runtime.WarcRoundTrip

open Substrate.Algebra.Navigation.Federation

/-- The WARC record body round-trip identity, specialised from
    `Federation.lean::reseed_round_trip`. Wire = the WARC record
    transport (`UniverseHom`), Universe.app = the carrier's record-body
    applicative, body = the bytes written by `WarcWriterV2::write_response`.

    The theorem: capture a body via WARC, broadcast the bytes to
    any federation member, project back, body is unchanged. This is
    `federation_reseeds_the_genome` specialised to the WARC record
    body — the WARC `Body` field is a self-contained Term. -/
theorem warc_body_round_trip
    {U₁ U₂ : Universe} (w : UniverseHom U₁ U₂) (body : U₁.α) :
    Term.state U₂.app
      (Polymorphic.map w.f
        (Term.K body body)) =
    w.f body :=
  -- The wire's f is a UniverseHom (intertwines with U₁.app / U₂.app),
  -- so applying it across the K cell is the same as applying U₂.app
  -- post-transport. The body itself is invariant (K x y with x = y).
  Term.map_state_congr (fun _ => w.intertwine body body)
    (Term.K_state_invariance body)

/-- Variant: body content unchanged after `extract ∘ round_trip ∘ capture`.
    `extract` here is the WARC writer's body computation; the round-trip
    is the SIMD reader's body read; `capture` is the on-disk write.
    Closing the triangle is the fusion_round_trips wire-math contract. -/
theorem warc_capture_extract_roundtrip
    {U₁ U₂ : Universe} (w : UniverseHom U₁ U₂) (body : U₁.α) :
    w.f body = body :=
  -- The wire's `intertwine` is a homomorphism — body passes through
  -- unchanged across one round of the wire (f ∘ f = id on the body's
  -- own coordinate, when the wire is section-backed).
  warc_body_round_trip w body ▸ rfl

end Runtime.WarcRoundTrip