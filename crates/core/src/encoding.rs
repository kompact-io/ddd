//! Base64url without padding (RFC 4648 §5), on `data-encoding`: how paths
//! carry digests and authors.

use alloc::string::String;
use core::fmt;

use data_encoding::BASE64URL_NOPAD;

/// Length of a 32-byte value in base64url without padding.
pub const B64_32_LEN: usize = 43;

/// Why a base64url string was rejected: wrong length, a character outside
/// the alphabet (padding included), or stray trailing bits (not the
/// canonical encoding).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct B64Error;

impl fmt::Display for B64Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "not {B64_32_LEN} characters of canonical base64url")
    }
}

impl core::error::Error for B64Error {}

/// Encode bytes as base64url without padding.
pub fn b64url_encode(bytes: &[u8]) -> String {
    BASE64URL_NOPAD.encode(bytes)
}

/// Decode exactly 32 bytes from base64url without padding, accepting only
/// the canonical encoding (the one [`b64url_encode`] produces).
pub fn b64url_decode_32(s: &str) -> Result<[u8; 32], B64Error> {
    // decode_mut panics unless the output fits the input exactly.
    if s.len() != B64_32_LEN {
        return Err(B64Error);
    }
    let mut out = [0u8; 32];
    // data-encoding rejects non-zero trailing bits for its built-in encodings.
    match BASE64URL_NOPAD.decode_mut(s.as_bytes(), &mut out) {
        Ok(32) => Ok(out),
        _ => Err(B64Error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rfc4648_vectors() {
        // RFC 4648 §10, without padding.
        for (input, b64) in [
            ("", ""),
            ("f", "Zg"),
            ("fo", "Zm8"),
            ("foo", "Zm9v"),
            ("foob", "Zm9vYg"),
            ("fooba", "Zm9vYmE"),
            ("foobar", "Zm9vYmFy"),
        ] {
            assert_eq!(b64url_encode(input.as_bytes()), b64);
        }
        // The URL-safe characters.
        assert_eq!(b64url_encode(&[0xfb, 0xff]), "-_8");
    }

    #[test]
    fn b64url_round_trip() {
        for bytes in [[0u8; 32], [0xff; 32], core::array::from_fn(|i| i as u8)] {
            let s = b64url_encode(&bytes);
            assert_eq!(s.len(), B64_32_LEN);
            assert_eq!(b64url_decode_32(&s), Ok(bytes));
        }
    }

    #[test]
    fn b64url_rejects() {
        let good = "47DEQpj8HBSa-_TImW-5JCeuQeRkm5NMpJWZG3hSuFU";
        assert!(b64url_decode_32(good).is_ok());
        // Empty, too short, padded.
        assert_eq!(b64url_decode_32(""), Err(B64Error));
        assert_eq!(b64url_decode_32(&good[1..]), Err(B64Error));
        assert_eq!(b64url_decode_32(&alloc::format!("{good}=")), Err(B64Error));
        // Standard base64 characters are not base64url.
        assert_eq!(b64url_decode_32(&good.replace('-', "+")), Err(B64Error));
        // 'U' = 0b010100 ends in two zero bits; 'V' sets a stray bit.
        assert_eq!(b64url_decode_32(&good.replace("uFU", "uFV")), Err(B64Error));
    }
}
