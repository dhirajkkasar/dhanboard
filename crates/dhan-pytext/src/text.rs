//! Python's decoding of bytes and `str.title`.

/// Python's `bytes.decode("utf-8-sig")`: one leading byte order mark dropped.
///
/// # Errors
/// The message of Python's `UnicodeDecodeError`, word for word; positions count from after
/// the mark, as Python's do.
pub fn decode_utf8_sig(bytes: &[u8]) -> Result<String, String> {
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    match std::str::from_utf8(bytes) {
        Ok(text) => Ok(text.to_owned()),
        Err(e) => {
            let at = e.valid_up_to();
            let (len, reason) = match e.error_len() {
                None => (bytes.len() - at, "unexpected end of data"),
                Some(n) if is_start(bytes[at]) => (n, "invalid continuation byte"),
                Some(n) => (n, "invalid start byte"),
            };
            Err(if len == 1 {
                format!(
                    "'utf-8' codec can't decode byte 0x{:02x} in position {at}: {reason}",
                    bytes[at]
                )
            } else {
                format!(
                    "'utf-8' codec can't decode bytes in position {at}-{}: {reason}",
                    at + len - 1
                )
            })
        }
    }
}

/// Whether a byte can start a UTF-8 sequence of more than one byte.
fn is_start(b: u8) -> bool {
    (0xc2..=0xf4).contains(&b)
}

/// Python's `bytes.decode("utf-8-sig", errors="replace")`.
pub fn decode_utf8_sig_lossy(bytes: &[u8]) -> String {
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    String::from_utf8_lossy(bytes).into_owned()
}

/// Python's `str.title()`: a cased letter after an uncased character is upper case, the
/// others lower case.
pub fn title(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut previous_cased = false;
    for c in s.chars() {
        let cased = c.is_lowercase() || c.is_uppercase();
        if cased && previous_cased {
            out.push_str(&crate::lower(&c.to_string()));
        } else if cased {
            out.push_str(&crate::upper(&c.to_string()));
        } else {
            out.push(c);
        }
        previous_cased = cased;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decode_as_python() {
        let err = |b: &[u8]| decode_utf8_sig(b).unwrap_err();
        assert_eq!(
            err(b"\xef\xbb\xbfab\xff"),
            "'utf-8' codec can't decode byte 0xff in position 2: invalid start byte"
        );
        assert_eq!(
            err(b"ab\xe4\x41"),
            "'utf-8' codec can't decode byte 0xe4 in position 2: invalid continuation byte"
        );
        assert_eq!(
            err(b"ab\xe4\xb8"),
            "'utf-8' codec can't decode bytes in position 2-3: unexpected end of data"
        );
        assert_eq!(
            err(b"\xe4\xb8\x41"),
            "'utf-8' codec can't decode bytes in position 0-1: invalid continuation byte"
        );
        assert_eq!(
            err(b"\xef\xbb"),
            "'utf-8' codec can't decode bytes in position 0-1: unexpected end of data"
        );
        assert_eq!(
            decode_utf8_sig(b"\xef\xbb\xbf\xef\xbb\xbfx").expect("valid"),
            "\u{feff}x"
        );
        assert_eq!(
            decode_utf8_sig_lossy(b"\xf0\x80\x80a\xed\xa0\x80"),
            "\u{fffd}\u{fffd}\u{fffd}a\u{fffd}\u{fffd}\u{fffd}"
        );
        assert_eq!(title("SEP"), "Sep");
        assert_eq!(title("o'neil 2x"), "O'Neil 2X");
    }
}
