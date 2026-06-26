//! Australian-identifier checksums — the per-domain `/` for the deterministic [`crate::detect`]
//! sweep. The scanning (email/IP/phone/card/AU-ID candidate-finding) lives in [`crate::detect`]; this
//! module is just the structural validators it dispatches to: Luhn (cards), the TFN weighted mod-11,
//! the ABN subtract-1 mod-89, and the Medicare weighted mod-10.

fn to_digits(s: &str) -> Vec<u32> {
    s.bytes()
        .filter(u8::is_ascii_digit)
        .map(|b| u32::from(b - b'0'))
        .collect()
}

/// Luhn (mod-10) checksum — credit cards.
#[must_use]
pub fn luhn_ok(s: &str) -> bool {
    let d = to_digits(s);
    if d.is_empty() {
        return false;
    }
    let mut sum = 0u32;
    for (i, &v) in d.iter().rev().enumerate() {
        let mut v = v;
        if i % 2 == 1 {
            v *= 2;
            if v > 9 {
                v -= 9;
            }
        }
        sum += v;
    }
    sum % 10 == 0
}

/// 9-digit Australian Tax File Number — weighted mod-11 (weights 1,4,3,7,5,8,6,9,10).
#[must_use]
pub fn tfn_ok(s: &str) -> bool {
    const W: [u32; 9] = [1, 4, 3, 7, 5, 8, 6, 9, 10];
    let d = to_digits(s);
    if d.len() != 9 {
        return false;
    }
    let sum: u32 = d.iter().zip(W).map(|(v, w)| v * w).sum();
    sum % 11 == 0
}

/// 11-digit Australian Business Number — subtract 1 from the first digit, weighted mod-89
/// (weights 10,1,3,5,7,9,11,13,15,17,19).
#[must_use]
pub fn abn_ok(s: &str) -> bool {
    const W: [u32; 11] = [10, 1, 3, 5, 7, 9, 11, 13, 15, 17, 19];
    let mut d = to_digits(s);
    if d.len() != 11 {
        return false;
    }
    d[0] = d[0].wrapping_sub(1);
    let sum: u32 = d.iter().zip(W).map(|(v, w)| v.wrapping_mul(w)).sum();
    sum % 89 == 0
}

/// 10–11-digit Medicare card — 8 base digits; the 9th is the check digit
/// (weights 1,3,7,9,1,3,7,9 on d[..8], sum % 10 == d[8]).
#[must_use]
pub fn medicare_ok(s: &str) -> bool {
    const W: [u32; 8] = [1, 3, 7, 9, 1, 3, 7, 9];
    let d = to_digits(s);
    if d.len() < 10 {
        return false;
    }
    let sum: u32 = d[..8].iter().zip(W).map(|(v, w)| v * w).sum();
    sum % 10 == d[8]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn luhn_validates_known_test_card() {
        assert!(luhn_ok("4111111111111111")); // Visa test number
        assert!(!luhn_ok("4111111111111112"));
    }

    #[test]
    fn tfn_checksum() {
        assert!(tfn_ok("123456782")); // weighted mod-11 sum = 99
        assert!(!tfn_ok("123456789"));
    }

    #[test]
    fn abn_checksum() {
        assert!(abn_ok("51824753556")); // the ATO algorithm's canonical example
        assert!(!abn_ok("51824753557"));
    }

    #[test]
    fn medicare_checksum() {
        assert!(medicare_ok("2123456701"));
        assert!(!medicare_ok("2123456711"));
    }
}
