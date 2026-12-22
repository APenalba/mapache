//! The little of protobuf that Waze's messages need.

#[derive(Clone, Copy)]
enum Value<'a> {
    Number(u64),
    Bytes(&'a [u8]),
    /// Fixed-width fields, which none of our messages use.
    Skipped,
}

pub struct Message<'a>(Vec<(u64, Value<'a>)>);

impl<'a> Message<'a> {
    /// `None` when the bytes are damaged.
    pub fn parse(mut bytes: &'a [u8]) -> Option<Self> {
        let mut fields = Vec::new();
        while !bytes.is_empty() {
            let key = take_varint(&mut bytes)?;
            let value = match key & 7 {
                0 => Value::Number(take_varint(&mut bytes)?),
                2 => {
                    let length = usize::try_from(take_varint(&mut bytes)?).ok()?;
                    Value::Bytes(take(&mut bytes, length)?)
                }
                1 => take(&mut bytes, 8).map(|_| Value::Skipped)?,
                5 => take(&mut bytes, 4).map(|_| Value::Skipped)?,
                _ => return None,
            };
            fields.push((key >> 3, value));
        }
        Some(Self(fields))
    }

    pub fn number(&self, field: u64) -> Option<u64> {
        self.0.iter().rev().find_map(|(key, value)| match value {
            Value::Number(number) if *key == field => Some(*number),
            _ => None,
        })
    }

    pub fn all(&self, field: u64) -> impl Iterator<Item = &'a [u8]> {
        self.0.iter().filter_map(move |(key, value)| match value {
            Value::Bytes(bytes) if *key == field => Some(*bytes),
            _ => None,
        })
    }

    pub fn bytes(&self, field: u64) -> Option<&'a [u8]> {
        self.all(field).last()
    }

    pub fn text(&self, field: u64) -> Option<&'a str> {
        std::str::from_utf8(self.bytes(field)?).ok()
    }

    pub fn message(&self, field: u64) -> Option<Message<'a>> {
        Message::parse(self.bytes(field)?)
    }
}

fn take<'a>(bytes: &mut &'a [u8], length: usize) -> Option<&'a [u8]> {
    let (taken, rest) = bytes.split_at_checked(length)?;
    *bytes = rest;
    Some(taken)
}

fn take_varint(bytes: &mut &[u8]) -> Option<u64> {
    let mut value = 0;
    for shift in (0..64).step_by(7) {
        let byte = take(bytes, 1)?[0];
        value |= u64::from(byte & 0x7f) << shift;
        if byte < 0x80 {
            return Some(value);
        }
    }
    None
}

#[derive(Default)]
pub struct Writer(Vec<u8>);

impl Writer {
    /// Negative numbers go in as `i64 as u64`, as protobuf's plain `int32` does.
    pub fn number(mut self, field: u64, value: u64) -> Self {
        self.varint(field << 3);
        self.varint(value);
        self
    }

    pub fn bytes(mut self, field: u64, value: impl AsRef<[u8]>) -> Self {
        let value = value.as_ref();
        self.varint(field << 3 | 2);
        self.varint(value.len() as u64);
        self.0.extend_from_slice(value);
        self
    }

    pub fn finish(self) -> Vec<u8> {
        self.0
    }

    fn varint(&mut self, mut value: u64) {
        while value >= 0x80 {
            self.0.push(value as u8 | 0x80);
            value >>= 7;
        }
        self.0.push(value as u8);
    }
}
