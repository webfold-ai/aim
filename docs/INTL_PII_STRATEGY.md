# International PII — consolidation strategy & regional data reference

Research backing pii-svc's expansion from AU-focused to broad multi-locale PII
detection. Thesis (yours): *someone has already implemented per-region PII
validation; consolidate the best, reimplement the algorithms in Rust, stay fast.*
The research confirms it — with one important licence nuance.

> Scope note: pii-svc is **deterministic regex + checksum**, Apache-2.0, and
> `deny.toml` is **permissive-only** (MIT/Apache/BSD/ISC/MPL/Unicode/Zlib — **no
> LGPL/GPL**), CI-enforced by `cargo deny`. That constraint drives every
> "depend vs reimplement" call below.

## 1. Where the prior art is (and what we may use)

| Project | What | Licence | Use for pii-svc |
|---|---|---|---|
| **python-stdnum** (arthurdejong) | The canonical validator: ~250 formats / ~90 countries, all with checksums (ISO 7064, Luhn, Verhoeff, mod-11/97) | **LGPL-2.1** | **Reference only — do NOT depend.** LGPL fails our `deny.toml`. Algorithms are public standards → reimplement freely; just don't copy its source/tables verbatim. |
| **koblas/stdnum-js** | Faithful MIT port of python-stdnum (~100 countries) | **MIT** ✅ | **Primary source to port from.** Permissive → may copy-with-attribution. Cross-check vectors against python-stdnum. |
| **Edditoria/validid** | HK/TW/KR/CN personal IDs in depth | **MIT** ✅ | Supplement for TW/HK personal IDs (absent from stdnum). |
| **Microsoft Presidio** | Per-country *recognizers* (regex + context + checksum) | **MIT** | Reference for recognizer patterns + context words + which entities matter per locale. |
| **worka-ai/pii**, **pii-vault** | Young Rust PII detectors w/ some checksums | Apache/MIT ✅ | Mine for patterns + test vectors; too immature to depend on. |
| **cloakrs** (kadir) | Rust, US/NL/UK/IN/BR/DE/FR locale bundles | MIT | Already benchmarked; reference for locale-bundle structure. |

**There is no Rust port of python-stdnum.** That is the gap pii-svc fills — a
fast, permissive, Rust-native national-ID validator set.

**Licence verdict in one line:** *reimplement the algorithms* (public standards),
*copy patterns/tables from MIT sources (stdnum-js, Presidio)*, *never depend on
or copy LGPL python-stdnum.*

## 2. Rust crates — depend vs reimplement

**Depend on (permissive + mature):**

| Crate | Licence | Why |
|---|---|---|
| **`phonenumber`** | **Apache-2.0** | Region-aware phone parse/validate/format/type via Google libphonenumber metadata (also Apache-2.0). **Solves the US/intl phone gap** the benchmark exposed — replaces our AU-only regex with full global coverage. |
| **`iban_validate`** | MIT/Apache | ISO 13616 mod-97 **+ per-country length/BBAN**; `no_std`, optional `zeroize`. Better than our hand-rolled IBAN. |
| **`luhn3`** | MIT | Card/Luhn (or keep our ~12-line impl). |
| `iso_iec_7064` (opt) | MIT/Apache | All 8 ISO 7064 systems; or vendor the 2–3 we use (MOD 11-2, 97-10, 11-10). 0.1.x → prefer vendoring. |
| `mrtd` (opt) | MIT/Apache | Passport MRZ + check digits, if we parse MRZ lines. |

**Reimplement as small std-only `fn(&str) -> bool` (no good crate exists):** every
national-ID checksum. Each is ~10–25 lines; most are an ISO 7064 variant or a
weighted-sum-mod-N. This is exactly what `crates/pii-core/src/intl.rs` already
does (and the research cross-validated those impls).

## 3. Per-locale checksum matrix — what we can *validate* vs *only structure-match*

Precision tiering for a deterministic detector. **Validatable** = self-contained
checksum we compute and reject on (near-zero false positives). **Structure-only**
= no public checksum → rely on length + embedded date/region/gender + context
(inherently noisier; recommend context-gating).

### Validatable (compute & reject) — port these

| Locale | ID | Algorithm | In stdnum? | Status in pii-svc |
|---|---|---|---|---|
| US | SSN | area/group/serial range rules | ✅ | ✅ done |
| Generic | IBAN | ISO 7064 mod-97-10 + country length | ✅ | ⏳ swap to `iban_validate` |
| UK | NHS | mod-11 (weights 10..2) | ✅ | ✅ done |
| France | NIR | key = 97 − (body mod 97) | ✅ | ✅ done |
| Spain | DNI / NIE | mod-23 letter (NIE: X/Y/Z→0/1/2) | ✅ | ✅ DNI done; NIE todo |
| Poland | PESEL / NIP | weighted mod-10 / mod-11 | ✅ | ✅ PESEL done; NIP todo |
| Korea | RRN | weighted mod-11 [2..9,2..5] | ✅ | ✅ done (confirmed) |
| China | Resident ID | **ISO 7064 MOD 11-2** (last may be X) | ✅ | ✅ done (confirmed) |
| India | Aadhaar / PAN | Verhoeff / structural | ✅ | ✅ done (confirmed) |
| Japan | My Number / Corp | mod-11 (`≤1→0` on **remainder**) / mod-9 | ✅ | ✅ My Number done; Corp todo |
| Turkey | TCKN | two check digits | ✅ | ✅ done (confirmed) |
| Thailand | PIN | mod-11 (weights 13..2) | ✅ | ✅ done (confirmed) |
| Taiwan | National ID | letter→code + weighted mod-10 | ❌ (cite Wikipedia) | ✅ done (confirmed) |
| New Zealand | IRD | mod-11 + fallback weights | ✅ | ✅ done (confirmed) |
| Netherlands | BSN | 11-test (elfproef) | ✅ | ⏳ todo |
| Germany | Steuer-ID | **ISO 7064 MOD 11,10** | ✅ | ⏳ todo |
| Italy | Codice Fiscale | per-char value tables → mod-26 → letter | ✅ | ⏳ todo (have tables) |
| Singapore | NRIC/FIN | weighted mod-11 → letter (offset S/F+0,T/G+4,M+3) | ❌ reverse-eng | ⏳ todo (mark M best-effort) |
| AU | TFN/ABN/Medicare | mod-11 / mod-89 / mod-10 | (partial) | ✅ done (+ now spaced) |
| UAE | Emirates ID | `784` + 15 digits + Luhn (unofficial) | ❌ | ✅ done (mark Luhn best-effort) |
| Israel | Teudat Zehut | 9-digit **Luhn** (zero-pad) | ✅ | ⏳ todo |
| Saudi | National ID / Iqama | 10 digits, lead 1=citizen/2=resident + Luhn | ❌ | ⏳ todo |

### Structure / context-only (no public checksum) — lower precision, gate with context

| Locale | ID | What's available | Recommendation |
|---|---|---|---|
| Indonesia | NIK | 16 digits: region + `DDMMYY` (day+40=female) + serial | validate date + region code; require context word |
| Philippines | PSN / TIN | PSN 12 random digits; TIN 9 (+branch), algo unpublished | length + context only |
| Vietnam | CCCD | 12 digits: province + century/gender + birth-year + random | validate province/gender; context |
| Cambodia | National ID | format/algo **unpublished** | lowest confidence; context-required |
| Malaysia | NRIC/MyKad | 12 digits: `YYMMDD` + place-of-birth + serial (last=gender) | validate date + PB code; **no checksum** |

**Design implication:** the structure-only set argues for adding a lightweight
**context-keyword gate** (e.g. only emit `ID_NIK` when "NIK"/"KTP" is nearby) so
these don't tank precision — the one capability pii-svc currently lacks vs
Presidio. This is the highest-value architectural add for breadth-with-precision.

## 4. What data matters per region (regulatory drivers)

Detection priorities aren't uniform — each jurisdiction makes specific
identifiers legally "sensitive." Prioritise by what the local law protects.

| Region | Highest-value identifiers | Sensitive-category driver |
|---|---|---|
| **US** | SSN, ITIN, EIN, driver licence, MRN/health plan #, bank/routing, PAN | HIPAA **18 Safe-Harbor identifiers** (§164.514(b)(2)); GLBA (financial); CCPA/CPRA |
| **EU/UK** | National IDs (DE Steuer-ID, FR NIR, ES DNI, IT CF, PL PESEL, NL BSN), UK NINO/NHS, IBAN, VAT, passport | GDPR Art. 9 **special categories** (health, biometric, genetic, race, religion…); UK DPA |
| **APAC** | IN Aadhaar/PAN, CN Resident ID, JP My Number, KR RRN, SG NRIC/FIN, MY NRIC, ID NIK, TH PIN, VN CCCD, TW ID | India DPDP, China **PIPL**, Japan APPI, Korea **PIPA** (RRN extra-protected, Art. 24-2), SG/MY PDPA, TH PDPA |
| **Middle East** | UAE Emirates ID, Saudi National ID/Iqama, Qatar QID, Bahrain CPR, Egypt NID, Israel ID | UAE PDPL/DIFC/ADGM, Saudi PDPL, Qatar Law 13/2016, **religion is an explicit special category region-wide** |
| **ANZ** | AU TFN/ABN/Medicare, NZ IRD/NHI | AU Privacy Act (TFN Rule s17 — separate from "sensitive info"); NZ Privacy Act 2020 + Health Information Privacy Code |
| **Everywhere** | email, phone (E.164), PAN, IBAN/SWIFT, IP, MAC, passport, biometric, health, gelocation, crypto wallet | GDPR (IP = personal data per **CJEU Breyer C-582/14**); PCI DSS (PAN/SAD); HIPAA |

Cross-cutting facts worth baking in:
- **PAN**: Luhn + IIN prefixes — **include Mastercard 2-series `2221–2720`** (a common gap), Amex `34/37` = 15 digits.
- **IBAN** length is fixed per country (15 Norway … 34 Malta) — validate length by country code (the `iban_validate` crate does this).
- **IP** is personal data under GDPR (Recital 30 + Breyer); IPv6 now covered.
- **Religion / health / biometric** are special categories nearly universally — high-sensitivity even without a number format.

## 5. Recommended consolidation plan for pii-svc

1. **Phone → depend on `phonenumber`** (Apache-2.0). Replace the AU-only regex with region-aware validation; closes the US/intl phone gap cleanly. Biggest single win.
2. **IBAN → depend on `iban_validate`** (MIT/Apache). Drop the hand-rolled mod-97 for proper per-country validation.
3. **National IDs → port from `stdnum-js` (MIT), cross-checked vs python-stdnum**, as the `intl.rs` registry of `fn(&str)->bool` validators. ~30 validatable locales; the research lists exact algorithms. Already done & cross-confirmed: US, UK NHS, FR, ES DNI, PL PESEL, KR, CN, IN, JP, TR, TH, TW, NZ, UAE.
4. **Add a context-keyword gate** for the structure-only set (Indonesia, Philippines, Vietnam, Cambodia, Malaysia) and as a precision booster generally — the one capability gap vs Presidio.
5. **Keep it fast & permissive**: vendor the 2–3 ISO 7064 variants we need; carry Apache `NOTICE`/attribution for libphonenumber + stdnum-js. `cargo deny` stays green.

### Sources (primary)
python-stdnum https://github.com/arthurdejong/python-stdnum · stdnum-js (MIT) https://github.com/koblas/stdnum-js · Presidio https://github.com/microsoft/presidio · phonenumber https://github.com/whisperfish/rust-phonenumber · libphonenumber https://github.com/google/libphonenumber · iban_validate https://github.com/ThomasdenH/iban_validate · GDPR Art.9 https://gdpr-info.eu/art-9-gdpr/ · CJEU Breyer https://eur-lex.europa.eu/legal-content/EN/TXT/?uri=CELEX:62014CJ0582 · HIPAA de-id https://www.hhs.gov/hipaa/for-professionals/special-topics/de-identification/index.html · PCI SSC https://www.pcisecuritystandards.org/ · Italy CF, Taiwan ID, Singapore NRIC algorithms per python-stdnum source + Wikipedia + ngiam.net.
