//! Lower-case hex: SHA-256 digests and the keys in the link's files.

pub fn encode(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// `None` unless `text` is exactly `N` bytes of hex.
pub fn decode<const N: usize>(text: &str) -> Option<[u8; N]> {
    // Hex digits only: the number parser below would also take a sign ("+f").
    if text.len() != N * 2 || !text.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let mut bytes = [0u8; N];
    for (index, byte) in bytes.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&text[index * 2..index * 2 + 2], 16).ok()?;
    }
    Some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_and_rejects_bad_input() {
        let bytes = [0x00, 0x7f, 0xab, 0xff];

        assert_eq!(encode(&bytes), "007fabff");
        assert_eq!(decode::<4>("007fabff"), Some(bytes));
        assert_eq!(decode::<4>("007fab"), None);
        assert_eq!(decode::<4>("007fabzz"), None);
        assert_eq!(decode::<2>("éé"), None);
        assert_eq!(decode::<2>("+f+f"), None);
    }
}
