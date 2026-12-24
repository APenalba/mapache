//! Framing: magic, header, CRC and payload.

const MAGIC: [u8; 4] = *b"nAl@";
const HEADER: usize = 16;
const FROM_PHONE: u8 = 6;
/// The dash only sends short messages. A longer length is a damaged header.
const MAX_INBOUND: usize = 256;

const CRC_TABLE: [u32; 256] = {
    let mut table = [0u32; 256];
    let mut i = 0;
    while i < 256 {
        let mut crc = (i as u32) << 24;
        let mut bit = 0;
        while bit < 8 {
            crc = if crc & 0x8000_0000 != 0 {
                (crc << 1) ^ 0x04C1_1DB7
            } else {
                crc << 1
            };
            bit += 1;
        }
        table[i] = crc;
        i += 1;
    }
    table
};

/// CRC-32/MPEG-2 over several slices as if they were one.
fn crc(parts: &[&[u8]]) -> u32 {
    let mut crc = u32::MAX;
    for byte in parts.iter().copied().flatten() {
        crc = (crc << 8) ^ CRC_TABLE[usize::from((crc >> 24) as u8 ^ byte)];
    }
    crc
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    pub command: u8,
    pub payload: Vec<u8>,
}

/// Encodes a message from the phone. `is_data` marks the payload as a block of data instead of a
/// plain value, and the dash ignores some commands when it is wrong. The payload comes in parts so
/// that a picture needs no extra copy.
pub fn encode(command: u8, is_data: bool, payload: &[&[u8]]) -> Vec<u8> {
    let length: usize = payload.iter().map(|part| part.len()).sum();
    let mut frame = Vec::with_capacity(HEADER + length);
    frame.extend_from_slice(&MAGIC);
    frame.extend_from_slice(&[1, FROM_PHONE, command]);
    frame.extend_from_slice(&(length as u32).to_le_bytes());
    frame.push(is_data.into());
    frame.extend_from_slice(&[0; 4]);
    for part in payload {
        frame.extend_from_slice(part);
    }
    let crc = crc(&[&frame[..12], &frame[HEADER..]]);
    frame[12..HEADER].copy_from_slice(&crc.to_le_bytes());
    frame
}

/// Puts frames together from bytes that arrive cut anywhere.
pub struct Decoder {
    buffer: Vec<u8>,
    longest: usize,
    pub damaged: u32,
}

impl Default for Decoder {
    /// For what the dash sends.
    fn default() -> Self {
        Self::new(MAX_INBOUND)
    }
}

impl Decoder {
    pub fn new(longest: usize) -> Self {
        Self {
            buffer: vec![],
            longest,
            damaged: 0,
        }
    }

    pub fn push(&mut self, bytes: &[u8]) {
        self.buffer.extend_from_slice(bytes);
    }

    pub fn next_frame(&mut self) -> Option<Frame> {
        loop {
            self.skip_to_magic();
            let header = self.buffer.first_chunk::<HEADER>()?;
            let length = u32::from_le_bytes([header[7], header[8], header[9], header[10]]) as usize;
            let expected = u32::from_le_bytes([header[12], header[13], header[14], header[15]]);
            let command = header[6];
            if length <= self.longest {
                let payload = self.buffer.get(HEADER..HEADER + length)?;
                if crc(&[&self.buffer[..12], payload]) == expected {
                    let payload = payload.to_vec();
                    self.buffer.drain(..HEADER + length);
                    return Some(Frame { command, payload });
                }
            }
            // Only step over the magic: a good frame may start inside the damaged one.
            self.damaged += 1;
            self.buffer.drain(..MAGIC.len());
        }
    }

    fn skip_to_magic(&mut self) {
        let found = self.buffer.windows(MAGIC.len()).position(|w| w == MAGIC);
        // Without a match the last three bytes may still be the start of one.
        let garbage = found.unwrap_or(self.buffer.len().saturating_sub(MAGIC.len() - 1));
        self.buffer.drain(..garbage);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn speed(kmh: u8) -> Vec<u8> {
        let mut frame = encode(65, false, &[&[0, kmh, 0]]);
        frame[5] = 3;
        let crc = crc(&[&frame[..12], &frame[HEADER..]]);
        frame[12..HEADER].copy_from_slice(&crc.to_le_bytes());
        frame
    }

    #[test]
    fn matches_bytes_captured_on_a_dash() {
        // maxdash vectors "challenge-response-84" and "bike-55".
        assert_eq!(
            encode(84, true, &[&[0x44, 0x34, 0x0E, 0x0A]]),
            [
                0x6E, 0x41, 0x6C, 0x40, 0x01, 0x06, 0x54, 0x04, 0, 0, 0, 0x01, 0x76, 0x9D, 0xBC,
                0xEF, 0x44, 0x34, 0x0E, 0x0A
            ]
        );
        let mut decoder = Decoder::default();
        decoder.push(&[
            0x6E, 0x41, 0x6C, 0x40, 0x01, 0x01, 0x37, 0x02, 0, 0, 0, 0, 0x2E, 0x00, 0x08, 0x07,
            0x01, 0x00,
        ]);
        let frame = decoder.next_frame().unwrap();
        assert_eq!((frame.command, frame.payload), (55, vec![1, 0]));
    }

    #[test]
    fn survives_cuts_noise_and_damage() {
        let mut damaged_length = speed(20);
        damaged_length[9] = 0xFF;
        let mut damaged_payload = speed(30);
        damaged_payload[17] ^= 1;
        let stream = [
            b"nAl".to_vec(),
            speed(10),
            damaged_length,
            damaged_payload,
            speed(40),
            b"n".to_vec(),
            speed(50),
        ]
        .concat();
        for cut in 1..40 {
            let mut decoder = Decoder::default();
            let mut speeds = vec![];
            for chunk in stream.chunks(cut) {
                decoder.push(chunk);
                while let Some(frame) = decoder.next_frame() {
                    speeds.push(frame.payload[1]);
                }
            }
            assert_eq!(speeds, [10, 40, 50], "in chunks of {cut}");
        }
    }

    #[test]
    fn rejects_damaged_lengths_without_rejecting_long_text() {
        let accepted = vec![b'x'; MAX_INBOUND];
        let too_long = vec![b'x'; MAX_INBOUND + 1];
        let mut decoder = Decoder::default();
        decoder.push(&encode(69, false, &[&accepted]));
        assert_eq!(decoder.next_frame().unwrap().payload.len(), MAX_INBOUND);

        decoder.push(&encode(69, false, &[&too_long]));
        decoder.push(&speed(40));
        let frame = decoder.next_frame().unwrap();
        assert_eq!((frame.command, frame.payload[1]), (65, 40));
        assert!(decoder.damaged > 0);
    }
}
