//! Our session ids: UUID version 4 (RFC 9562, section 5.4) in the lowercase hyphenated form, so
//! every id looks alike in a client's addresses. The 16 random bytes come from SQLite's
//! `randomblob`, the generator SQLite seeds from the operating system's (`/dev/urandom` through the
//! unix VFS): no second vendor for randomness (R3).

const HEX: &[u8; 16] = b"0123456789abcdef";

/// The text of a version 4 UUID made from `random`, with its version and variant bits set.
pub(crate) fn uuid_v4(mut random: [u8; 16]) -> String {
    random[6] = (random[6] & 0x0f) | 0x40;
    random[8] = (random[8] & 0x3f) | 0x80;
    let mut text = String::with_capacity(36);
    for (index, byte) in random.iter().enumerate() {
        if matches!(index, 4 | 6 | 8 | 10) {
            text.push('-');
        }
        text.push(char::from(HEX[usize::from(byte >> 4)]));
        text.push(char::from(HEX[usize::from(byte & 0x0f)]));
    }
    text
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn writes_the_rfc_example_layout() {
        assert_eq!(uuid_v4([0; 16]), "00000000-0000-4000-8000-000000000000");
        assert_eq!(uuid_v4([0xff; 16]), "ffffffff-ffff-4fff-bfff-ffffffffffff");
    }

    proptest! {
        /// Every id is 36 characters, lowercase hex in groups 8-4-4-4-12, version 4, variant 10.
        #[test]
        fn every_id_is_a_version_4_uuid(random in any::<[u8; 16]>()) {
            let id = uuid_v4(random);
            let groups: Vec<&str> = id.split('-').collect();
            prop_assert_eq!(groups.iter().map(|group| group.len()).collect::<Vec<_>>(), vec![8, 4, 4, 4, 12]);
            prop_assert!(id.bytes().all(|byte| byte == b'-' || HEX.contains(&byte)));
            prop_assert!(groups[2].starts_with('4'));
            prop_assert!(matches!(groups[3].as_bytes()[0], b'8' | b'9' | b'a' | b'b'));
        }

        /// Apart from the six fixed bits, the id is the random bytes: no two inputs that differ
        /// elsewhere give one id.
        #[test]
        fn keeps_the_122_random_bits(random in any::<[u8; 16]>()) {
            let hex: Vec<u8> = uuid_v4(random).bytes().filter(|c| *c != b'-').collect();
            let mut expected = random;
            expected[6] = (expected[6] & 0x0f) | 0x40;
            expected[8] = (expected[8] & 0x3f) | 0x80;
            let back: Vec<u8> = (0..16)
                .map(|i| u8::from_str_radix(std::str::from_utf8(&hex[i * 2..i * 2 + 2]).unwrap(), 16).unwrap())
                .collect();
            prop_assert_eq!(back, expected.to_vec());
        }
    }
}
