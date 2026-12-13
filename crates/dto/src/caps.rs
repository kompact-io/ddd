//! The deployment's limits, served at `GET /ddd/v1/`. Encoded like
//! everything else: fixed width, fields in order, big-endian, 24 bytes.

use alloc::vec::Vec;
use core::fmt;

/// Default maximum blob size: 32 KiB.
pub const DEFAULT_MAX_BLOB_SIZE: u64 = 32 * 1024;
/// Default maximum lifetime of blobs and refs: 30 days.
pub const DEFAULT_MAX_LIFETIME: u64 = 30 * 24 * 3600;
/// Bytes in the encoding.
pub const CAPS_LEN: usize = 24;

/// The deployment's limits, from `GET /ddd/v1/`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Capabilities {
    /// Bytes.
    pub max_blob_size: u64,
    /// Seconds, at least `max_ref_lifetime`.
    pub max_blob_lifetime: u64,
    /// Seconds.
    pub max_ref_lifetime: u64,
}

/// 32 KiB blobs; blobs and refs live up to 30 days.
impl Default for Capabilities {
    fn default() -> Capabilities {
        Capabilities {
            max_blob_size: DEFAULT_MAX_BLOB_SIZE,
            max_blob_lifetime: DEFAULT_MAX_LIFETIME,
            max_ref_lifetime: DEFAULT_MAX_LIFETIME,
        }
    }
}

/// A capabilities body that isn't [`CAPS_LEN`] bytes; holds the length.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CapsLengthError(pub usize);

impl fmt::Display for CapsLengthError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "capabilities are {CAPS_LEN} bytes, not {}", self.0)
    }
}

impl core::error::Error for CapsLengthError {}

impl Capabilities {
    /// `max_blob_size ‖ max_blob_lifetime ‖ max_ref_lifetime`.
    pub fn encode(&self) -> Vec<u8> {
        [
            self.max_blob_size,
            self.max_blob_lifetime,
            self.max_ref_lifetime,
        ]
        .map(u64::to_be_bytes)
        .concat()
    }

    /// Decode exactly [`CAPS_LEN`] bytes.
    pub fn decode(bytes: &[u8]) -> Result<Capabilities, CapsLengthError> {
        let b: &[u8; CAPS_LEN] = bytes.try_into().map_err(|_| CapsLengthError(bytes.len()))?;
        let n = |i: usize| u64::from_be_bytes(b[i..i + 8].try_into().expect("8 bytes"));
        Ok(Capabilities {
            max_blob_size: n(0),
            max_blob_lifetime: n(8),
            max_ref_lifetime: n(16),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_bytes() {
        let caps = Capabilities::default();
        let want = [
            [0, 0, 0, 0, 0, 0, 0x80, 0x00],
            [0, 0, 0, 0, 0, 0x27, 0x8d, 0x00],
            [0, 0, 0, 0, 0, 0x27, 0x8d, 0x00],
        ]
        .concat();
        assert_eq!(caps.encode(), want);
        assert_eq!(Capabilities::decode(&want), Ok(caps));
    }

    #[test]
    fn round_trip_and_length() {
        let caps = Capabilities {
            max_blob_size: 1,
            max_blob_lifetime: u64::MAX,
            max_ref_lifetime: 0,
        };
        let b = caps.encode();
        assert_eq!(Capabilities::decode(&b), Ok(caps));
        assert_eq!(Capabilities::decode(&b[1..]), Err(CapsLengthError(23)));
        assert_eq!(Capabilities::decode(&[]), Err(CapsLengthError(0)));
    }
}
