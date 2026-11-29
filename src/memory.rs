use crate::morse::pattern;

pub const SLOTS: usize = 4;
pub const MESSAGE_CAPACITY: usize = 48;
pub const PAGE: usize = 256;
pub type Slots = [Message; SLOTS];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Message {
    bytes: [u8; MESSAGE_CAPACITY],
    len: u8,
}

impl Message {
    pub const EMPTY: Self = Self {
        bytes: [0; MESSAGE_CAPACITY],
        len: 0,
    };

    pub fn from_text(text: &str) -> Option<Self> {
        let mut message = Self::EMPTY;
        let mut space = false;
        for byte in text.bytes() {
            if byte.is_ascii_whitespace() {
                space = message.len != 0;
                continue;
            }
            pattern(byte)?;
            if space {
                message.push(b' ')?;
                space = false;
            }
            message.push(byte.to_ascii_uppercase())?;
        }
        Some(message)
    }

    fn push(&mut self, byte: u8) -> Option<()> {
        *self.bytes.get_mut(usize::from(self.len))? = byte;
        self.len += 1;
        Some(())
    }

    pub fn bytes(&self) -> &[u8] {
        &self.bytes[..usize::from(self.len)]
    }

    pub fn text(&self) -> &str {
        core::str::from_utf8(self.bytes()).unwrap()
    }
}

const MAGIC: &[u8; 4] = b"CW01";
const RECORD_END: usize = 8 + SLOTS * (MESSAGE_CAPACITY + 1);

pub fn encode_page(sequence: u32, slots: &Slots) -> [u8; PAGE] {
    let mut page = [0xff; PAGE];
    page[..4].copy_from_slice(MAGIC);
    page[4..8].copy_from_slice(&sequence.to_le_bytes());
    for (message, field) in slots
        .iter()
        .zip(page[8..RECORD_END].chunks_exact_mut(MESSAGE_CAPACITY + 1))
    {
        field[0] = message.len;
        field[1..].copy_from_slice(&message.bytes);
    }
    let crc = crc32(&page[..RECORD_END]);
    page[RECORD_END..RECORD_END + 4].copy_from_slice(&crc.to_le_bytes());
    page
}

pub fn decode_page(page: &[u8; PAGE]) -> Option<(u32, Slots)> {
    let stored_crc = u32::from_le_bytes(page[RECORD_END..RECORD_END + 4].try_into().ok()?);
    if &page[..4] != MAGIC || stored_crc != crc32(&page[..RECORD_END]) {
        return None;
    }
    let sequence = u32::from_le_bytes(page[4..8].try_into().ok()?);
    let mut slots = [Message::EMPTY; SLOTS];
    for (message, field) in slots
        .iter_mut()
        .zip(page[8..RECORD_END].chunks_exact(MESSAGE_CAPACITY + 1))
    {
        let len = usize::from(field[0]);
        let text = core::str::from_utf8(field.get(1..1 + len)?).ok()?;
        *message = Message::from_text(text)?;
    }
    Some((sequence, slots))
}

pub fn sequence_is_newer(candidate: u32, current: u32) -> bool {
    (candidate.wrapping_sub(current) as i32) > 0
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xedb8_8320 & 0u32.wrapping_sub(crc & 1));
        }
    }
    !crc
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn message_normalization_and_limits() {
        assert_eq!(
            Message::from_text("  cq  n9iox / p  ").unwrap().text(),
            "CQ N9IOX / P"
        );
        assert!(Message::from_text("CQ ♥").is_none());
        assert!(
            Message::from_text(core::str::from_utf8(&[b'E'; MESSAGE_CAPACITY + 1]).unwrap())
                .is_none()
        );
    }

    #[test]
    fn valid_records_round_trip_and_torn_records_are_rejected() {
        let mut slots = [Message::EMPTY; SLOTS];
        slots[1] = Message::from_text("CQ DE N9IOX").unwrap();
        let mut page = encode_page(u32::MAX, &slots);
        assert_eq!(decode_page(&page), Some((u32::MAX, slots)));
        assert!(sequence_is_newer(0, u32::MAX));
        page[40] ^= 1;
        assert_eq!(decode_page(&page), None);
        assert_eq!(decode_page(&[0xff; PAGE]), None);
    }
}
