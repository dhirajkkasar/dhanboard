use sha2::{Digest, Sha256};

/// Lower-case hex SHA-256 of `text`, the form every Python `txn_id` hash uses.
pub fn sha256_hex(text: &str) -> String {
    hex::encode(Sha256::digest(text.as_bytes()))
}

/// The stable ID scheme shared by the importers and manual entry: `prefix` followed by the
/// SHA-256 of `parts` joined with `sep`, cut to `len` hex characters when given.
///
/// IDs must stay the same across re-imports, so never pass database IDs that can change,
/// and keep each importer's parts, separator and length exactly as the Python app had them
/// (they are listed with each importer).
///
/// Joining is ambiguous (`["a|b", "c"]` and `["a", "b|c"]` give the same ID), as it is in
/// Python; importers keep their Python parts so IDs match, and must not put free text that
/// can hold the separator in a part unless Python did.
pub fn stable_hash(prefix: &str, parts: &[&str], sep: &str, len: Option<usize>) -> String {
    debug_assert!(
        len.is_none_or(|n| n >= 12),
        "an ID cut to {len:?} hex characters would collide"
    );
    let digest = sha256_hex(&parts.join(sep));
    match len {
        Some(n) => format!("{prefix}{}", &digest[..n.min(digest.len())]),
        None => format!("{prefix}{digest}"),
    }
}

/// A float as Python's `str()`/`repr()` writes it, for IDs and messages that must match the
/// Python app character for character: `10.0`, `1e+16`, `1e-05`, `0.30000000000000004`,
/// `nan`, `inf`.
///
/// Python prints the shortest digits that read back to the same float, in fixed notation
/// when the decimal exponent is from -4 to 15, and in scientific notation otherwise, with at
/// least two exponent digits. Rust's `{:e}` gives the same shortest digits.
pub fn py_float_str(x: f64) -> String {
    if x.is_nan() {
        return "nan".into();
    }
    if x.is_infinite() {
        return if x > 0.0 { "inf".into() } else { "-inf".into() };
    }
    if x == 0.0 {
        return if x.is_sign_negative() {
            "-0.0".into()
        } else {
            "0.0".into()
        };
    }
    let sci = format!("{:e}", x.abs()); // e.g. "1.5e-7", "1e16"
    let (mantissa, exp) = sci.split_once('e').expect("{:e} always has an exponent");
    let exp: i32 = exp.parse().expect("{:e} exponent is an integer");
    let digits: String = mantissa.chars().filter(char::is_ascii_digit).collect();
    let sign = if x < 0.0 { "-" } else { "" };
    if (-4..16).contains(&exp) {
        let point = exp + 1; // digits before the decimal point
        let body = if point <= 0 {
            format!("0.{}{digits}", "0".repeat(point.unsigned_abs() as usize))
        } else {
            let point = point.unsigned_abs() as usize;
            if digits.len() > point {
                format!("{}.{}", &digits[..point], &digits[point..])
            } else {
                format!("{digits}{}.0", "0".repeat(point - digits.len()))
            }
        };
        format!("{sign}{body}")
    } else {
        let exp_sign = if exp < 0 { '-' } else { '+' };
        format!("{sign}{mantissa}e{exp_sign}{:02}", exp.unsigned_abs())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_python_hashlib() {
        // hashlib.sha256(b"abc").hexdigest()
        assert_eq!(
            sha256_hex("abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn floats_print_like_python() {
        // (f64 bits, Python repr()), generated with CPython 3.13.
        #[allow(clippy::unreadable_literal)]
        let cases: &[(u64, &str)] = &[
            (0x4024000000000000, "10.0"),
            (0x4341c37937e08000, "1e+16"),
            (0x3ee4f8b588e368f1, "1e-05"),
            (0x3f1a36e2eb1c432d, "0.0001"),
            (0x405edd2f1a9fbe77, "123.456"),
            (0x3e8421f5f40d8376, "1.5e-07"),
            (0x4341c37937e07fff, "9999999999999998.0"),
            (0x430c6bf526340000, "1000000000000000.0"),
            (0x3fd3333333333334, "0.30000000000000004"),
            (0xc004000000000000, "-2.5"),
            (0x4132d68700000000, "1234567.0"),
            (0x0000000000000001, "5e-324"),
            (0x7fefffffffffffff, "1.7976931348623157e+308"),
            (0x8000000000000000, "-0.0"),
            (0x4059000000000000, "100.0"),
            (0x3fe0000000000000, "0.5"),
            (0x4480f0cf064dd592, "1e+22"),
            (0x43e56a95319d63e1, "1.2345678901234567e+19"),
            (0x3eff75104d551d69, "3e-05"),
            (0x0000000000000000, "0.0"),
            (0x7ff0000000000000, "inf"),
            (0xfff0000000000000, "-inf"),
            (0x7ff8000000000000, "nan"),
            (0x3f1a36e2eb1c432d, "0.0001"),
            (0x3f1a36371ea531a8, "9.999e-05"),
            (0x4321c37937e08000, "2500000000000000.0"),
            (0x3ff0000000000001, "1.0000000000000002"),
        ];
        for &(bits, python) in cases {
            assert_eq!(py_float_str(f64::from_bits(bits)), python);
        }
    }

    #[test]
    fn prefixes_and_cuts() {
        let full = stable_hash("ppf_csv_", &["a", "b"], "|", None);
        assert_eq!(full, format!("ppf_csv_{}", sha256_hex("a|b")));
        assert_eq!(
            stable_hash("ibkr_", &["x"], "|", Some(16)),
            format!("ibkr_{}", &sha256_hex("x")[..16])
        );
    }
}
