//! Protobuf messages, read field by field without knowing the whole of them.
//!
//! What cannot be read ends a message: nothing here fails, and nothing is
//! copied.

/// One field of a message: a number, or bytes (a string, a nested message or
/// a hash).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Wire<'a> {
    Int(u64),
    Bytes(&'a [u8]),
}

fn varint(bytes: &mut &[u8]) -> Option<u64> {
    let mut value = 0u64;
    for shift in (0..64).step_by(7) {
        let (&byte, rest) = bytes.split_first()?;
        *bytes = rest;
        value |= u64::from(byte & 0x7f) << shift;
        if byte < 0x80 {
            return Some(value);
        }
    }
    None
}

/// The fields of a message with their numbers, as far as they can be read.
/// Those of a fixed width are left out.
pub(super) struct Fields<'a>(pub &'a [u8]);

impl<'a> Fields<'a> {
    fn cut(&mut self, len: usize) -> Option<&'a [u8]> {
        let (field, rest) = self.0.split_at_checked(len)?;
        self.0 = rest;
        Some(field)
    }
}

impl<'a> Iterator for Fields<'a> {
    type Item = (u64, Wire<'a>);

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            let key = varint(&mut self.0)?;
            let value = match key & 7 {
                0 => Wire::Int(varint(&mut self.0)?),
                1 => {
                    self.cut(8)?;
                    continue;
                }
                2 => {
                    let len = varint(&mut self.0)?;
                    Wire::Bytes(self.cut(usize::try_from(len).ok()?)?)
                }
                5 => {
                    self.cut(4)?;
                    continue;
                }
                _ => return None,
            };
            return Some((key >> 3, value));
        }
    }
}

/// Every field `number` of `message` that holds bytes.
pub(super) fn each(message: &[u8], number: u64) -> impl Iterator<Item = &[u8]> {
    Fields(message).filter_map(move |(at, value)| match value {
        Wire::Bytes(bytes) if at == number => Some(bytes),
        _ => None,
    })
}

/// The bytes at `path`, the numbers of the fields from the outermost message
/// to the one wanted.
pub(super) fn bytes<'a>(message: &'a [u8], path: &[u64]) -> Option<&'a [u8]> {
    path.iter()
        .try_fold(message, |message, &number| each(message, number).next())
}

/// The number at `path`. A message leaves out one that is 0.
pub(super) fn int(message: &[u8], path: &[u64]) -> Option<u64> {
    let (&last, outer) = path.split_last()?;
    Fields(bytes(message, outer)?).find_map(|(at, value)| match value {
        Wire::Int(int) if at == last => Some(int),
        _ => None,
    })
}

/// The numbers a repeated field packs into its bytes.
pub(super) fn numbers(mut packed: &[u8]) -> impl Iterator<Item = u64> {
    std::iter::from_fn(move || varint(&mut packed))
}

/// The text at `path`, unless it is empty.
pub(super) fn text<'a>(message: &'a [u8], path: &[u64]) -> Option<&'a str> {
    let text = std::str::from_utf8(bytes(message, path)?).ok()?;
    (!text.is_empty()).then_some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_is_read_as_far_as_it_can_be() {
        // {1: 300, 2: {1: "hi"}, 3: fixed64, 2: {1: "ho"}, 4: fixed32, 5: 1}
        let whole = [
            &b"\x08\xac\x02\x12\x04\x0a\x02hi\x19"[..],
            &[0xff; 8],
            b"\x12\x04\x0a\x02ho\x25",
            &[0xff; 4],
            b"\x28\x01",
        ]
        .concat();
        assert_eq!(int(&whole, &[1]), Some(300));
        assert_eq!(text(&whole, &[2, 1]), Some("hi"));
        assert_eq!(each(&whole, 2).count(), 2);
        assert_eq!(int(&whole, &[5]), Some(1));
        assert_eq!(int(&whole, &[2]), None);
        assert_eq!(bytes(&whole, &[1, 1]), None);
        for end in 0..whole.len() {
            assert!(Fields(&whole[..end]).count() < 5);
        }
        // A length beyond the end, one that has none, and a kind there is not.
        for broken in [&b"\x0a\x7fabc"[..], &[0xff; 20], b"\x0a\xff\xff", b"\x0b"] {
            assert_eq!(Fields(broken).next(), None);
        }
        assert_eq!(text(b"\x0a\x02\xff\xfe", &[1]), None);
    }
}
