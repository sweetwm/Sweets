//! base64 for the one wire field that carries bytes

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
const PAD: char = '=';

/// encodes `bytes` as standard padded base64.
pub fn encode_base64(bytes: &[u8]) -> String {
    let mut encoded = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let (second, third) = (chunk.get(1).copied(), chunk.get(2).copied());
        let packed = u32::from(chunk[0]) << 16
            | u32::from(second.unwrap_or(0)) << 8
            | u32::from(third.unwrap_or(0));
        let symbol = |shifted: u32| char::from(ALPHABET[(shifted & 0x3F) as usize]);
        encoded.push(symbol(packed >> 18));
        encoded.push(symbol(packed >> 12));
        encoded.push(second.map_or(PAD, |_| symbol(packed >> 6)));
        encoded.push(third.map_or(PAD, |_| symbol(packed)));
    }
    encoded
}

#[cfg(test)]
mod tests {
    use super::encode_base64;

    #[test]
    fn encodes_the_rfc_4648_test_vectors() {
        for (input, expected) in [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foob", "Zm9vYg=="),
            ("fooba", "Zm9vYmE="),
            ("foobar", "Zm9vYmFy"),
        ] {
            assert_eq!(encode_base64(input.as_bytes()), expected, "input {input:?}");
        }
    }

    #[test]
    fn encodes_every_byte_value_across_the_alphabet() {
        let bytes = (0..=u8::MAX).collect::<Vec<_>>();
        let encoded = encode_base64(&bytes);
        assert_eq!(encoded.len(), 344);
        assert!(encoded.ends_with("/w=="));
        assert!(encoded.starts_with("AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8gISIj"));
    }
}
