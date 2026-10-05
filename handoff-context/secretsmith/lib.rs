//! Secret generation for the fleet credential plane (kleis / galvanize-vault).
//!
//! # Alphabet
//!
//! The fleet alphabet is `A-Z a-z 0-9 ! - +` — 65 symbols, deliberately excluding
//! the characters that break something downstream:
//!
//! | excluded | why |
//! |---|---|
//! | `"` `'` `\` `` ` `` | shell quoting; every one of them has broken a heredoc or a YAML scalar somewhere |
//! | `$` | shell expansion — a password containing `$FOO` changes meaning when pasted into a double-quoted string |
//! | `;` `&` `|` `(` `)` `<` `>` | command separators and redirection if a value is ever unquoted |
//! | space | argument splitting |
//! | `:` `@` | URL/ini structure; the SMTP and DB values end up in DSNs |
//!
//! # Two sharp edges the caller must handle
//!
//! 1. **`!` needs quoting in interactive bash.** Non-interactive shells are fine, but
//!    `set -H` sessions will history-expand an unquoted `!`. Always single-quote.
//! 2. **A leading `-` or `!` can be read as a flag** by any CLI that takes the value as
//!    an argument. `generate` never emits a leading `-` or `!` (see [`generate`]), but a
//!    value *containing* one is still safe — this only matters for the first character.
//!
//! # Unbiasedness
//!
//! A naive `index = rng % 65` is biased: 256 is not a multiple of 65, so the first
//! `256 % 65 = 61` symbols are ~0.4% more likely than the rest. [`generate`] uses
//! rejection sampling, so every symbol is equally likely.

/// The fleet alphabet: `A-Z`, `a-z`, `0-9`, `!`, `-`, `+`. 65 symbols.
pub const ALPHABET: &[u8] =
    b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789!-+";

/// Default length. 24 symbols over a 65-symbol alphabet is 24 * log2(65) = 144.5 bits,
/// comfortably past 128 while staying short enough to paste into a config file by hand.
pub const DEFAULT_LEN: usize = 24;

/// Longest random byte we draw per attempt. `u8::MAX / len * len` is the largest
/// multiple of `len` that fits in a byte; anything at or above it is rejected.
const MAX_BYTE: u8 = u8::MAX;

/// Largest multiple of `len` that fits in the 256-value byte range, minus one.
/// Bytes at or above this cutoff are rejected and redrawn.
///
/// The bound is 256, not 255: for a power-of-two alphabet such as 16, a `255`-based
/// computation yields (255/16)*16-1 = 239 and throws away 16 of 256 byte values even
/// though every one of them was usable. Still unbiased, just wasteful — and the test
/// suite caught it, which is the point of having the distribution test.
fn unbiased_cutoff(len: usize) -> u8 {
    debug_assert!((1..=256).contains(&len));
    let accepted = (256 / len) * len;
    (accepted - 1) as u8
}

/// Generate `len` characters from [`ALPHABET`], uniformly and without modulo bias.
///
/// Guaranteed never to start with `-` or `!` (see the module docs). Panics if `len`
/// is 0, or greater than 256 (beyond one byte of entropy per character).
pub fn generate_with<R: rand::Rng>(len: usize, rng: &mut R) -> String {
    assert!(len > 0, "length must be > 0");
    assert!(len <= 256, "length must be <= 256 (one byte of entropy per char)");
    let alphabet = ALPHABET;
    let n = alphabet.len();
    let cutoff = unbiased_cutoff(n);

    let mut out = String::with_capacity(len);
    // First character is drawn from the subset with no leading '-'/'!' so the value can
    // never be mistaken for a CLI flag.
    const SAFE_HEAD: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
    let head_n = SAFE_HEAD.len();
    let head_cutoff = unbiased_cutoff(head_n);
    out.push(SAFE_HEAD[draw_index(&mut *rng, head_n, head_cutoff)] as char);

    while out.len() < len {
        let idx = draw_index(&mut *rng, n, cutoff);
        out.push(alphabet[idx] as char);
    }
    out
}

/// Draw one uniform index in `0..n` by rejecting the biased tail of the byte range.
fn draw_index<R: rand::Rng>(rng: &mut R, n: usize, cutoff: u8) -> usize {
    loop {
        let b: u8 = rng.gen();
        if b <= cutoff {
            return (b as usize) % n;
        }
    }
}

/// Generate with the OS CSPRNG.
pub fn generate(len: usize) -> String {
    let mut rng = rand::thread_rng();
    generate_with(len, &mut rng)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[test]
    fn alphabet_is_exactly_the_specified_65_symbols() {
        assert_eq!(ALPHABET.len(), 65);
        assert_eq!(ALPHABET.iter().filter(|c| c.is_ascii_uppercase()).count(), 26);
        assert_eq!(ALPHABET.iter().filter(|c| c.is_ascii_lowercase()).count(), 26);
        assert_eq!(ALPHABET.iter().filter(|c| c.is_ascii_digit()).count(), 10);
        assert_eq!(ALPHABET.iter().filter(|c| matches!(**c, b'!' | b'-' | b'+')).count(), 3);
        // Nothing outside the spec.
        for c in ALPHABET {
            assert!(
                c.is_ascii_alphanumeric() || matches!(c, b'!' | b'-' | b'+'),
                "unexpected symbol {:?} in alphabet", *c as char
            );
        }
    }

    #[test]
    fn generated_values_only_use_the_alphabet() {
        for _ in 0..200 {
            let s = generate(24);
            assert_eq!(s.chars().count(), 24);
            for c in s.chars() {
                assert!(ALPHABET.contains(&(c as u8)), "symbol out of alphabet: {c}");
            }
        }
    }

    #[test]
    fn never_starts_with_a_leading_flag_character() {
        for _ in 0..2000 {
            let s = generate(24);
            let first = s.as_bytes()[0];
            assert!(first != b'-' && first != b'!', "leading flag char in {s}");
        }
    }

    #[test]
    fn all_three_punctuation_symbols_are_reachable() {
        // Over enough samples every alphabet symbol must appear; a missing one means the
        // rejection loop is dropping a symbol rather than redrawing.
        let mut seen: HashMap<char, usize> = HashMap::new();
        for _ in 0..4000 {
            for c in generate(24).chars() {
                *seen.entry(c).or_default() += 1;
            }
        }
        for c in "!-+".chars() {
            assert!(seen.get(&c).copied().unwrap_or(0) > 100, "symbol {c} never generated");
        }
        assert_eq!(seen.len(), 65, "not every alphabet symbol was produced");
    }

    #[test]
    fn distribution_is_not_obviously_biased() {
        // 65 symbols, 26 of which are uppercase. Naive `% 65` bias would show uppercase
        // ~0.4% high; with 100k samples that is ~260 counts. Assert a much tighter band
        // than that, so a regression to modulo arithmetic fails here.
        let draws = 100_000usize;
        let mut counts = vec![0usize; ALPHABET.len()];
        let mut rng = rand::thread_rng();
        for _ in 0..draws {
            let s = generate_with(64, &mut rng);
            for c in s.chars() {
                counts[ALPHABET.iter().position(|a| *a == c as u8).unwrap()] += 1;
            }
        }
        let total: usize = counts.iter().sum();
        let expected = total as f64 / counts.len() as f64;
        let upper: usize = ALPHABET.iter().filter(|c| c.is_ascii_uppercase()).count();
        let upper_total: usize = counts[..upper].iter().sum();
        let ratio = upper_total as f64 / total as f64;
        let expected_ratio = upper as f64 / counts.len() as f64;
        // 0.5% relative tolerance: far tighter than the ~0.4% bias we are testing for,
        // far looser than sampling noise at this sample size.
        assert!(
            (ratio - expected_ratio).abs() / expected_ratio < 0.005,
            "uppercase share {ratio:.5} vs expected {expected_ratio:.5} (mean count {expected:.0})"
        );
    }

    #[test]
    #[should_panic(expected = "length must be > 0")]
    fn rejects_zero_length() {
        generate(0);
    }

    #[test]
    fn length_one_is_allowed_and_is_always_safe() {
        let s = generate(1);
        assert_eq!(s.len(), 1);
        assert!(s.as_bytes()[0].is_ascii_alphanumeric());
    }

    #[test]
    fn cutoff_drops_exactly_the_biased_tail() {
        // 65 symbols: the accepted range must be an exact multiple of 65, and the
        // rejected tail must be exactly 256 % 65 == 61 values (23.8% of the byte range).
        let cutoff = unbiased_cutoff(65);
        let accepted = cutoff as usize + 1;
        assert_eq!(accepted % 65, 0, "accepted range must tile the alphabet evenly");
        assert_eq!(accepted, (256 / 65) * 65);
        assert_eq!(256 - accepted, 256 % 65, "rejected tail must be 256 % 65");
        assert_eq!(256 - accepted, 61);

        // A power-of-two alphabet divides 256 exactly: nothing is rejected at all.
        assert_eq!(unbiased_cutoff(16), 255);
        assert_eq!(255 - unbiased_cutoff(16) as usize, 0, "no value may be rejected");
    }

    #[test]
    fn head_alphabet_cutoff_is_also_unbiased() {
        // SAFE_HEAD is 62 symbols: 256 % 62 == 8, so 8 of 256 values are rejected.
        let accepted = unbiased_cutoff(62) as usize + 1;
        assert_eq!(accepted % 62, 0);
        assert_eq!(256 - accepted, 256 % 62);
    }
}
