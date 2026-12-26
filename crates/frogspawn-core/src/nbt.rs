//! The form the game keeps its worlds' descriptions and its list of servers
//! in. Read with care: the files can come from anywhere.

use crate::{Error, Result};

/// How much one may hold: far more than any of the game's files do. Each
/// takes a few dozen times the room in memory that it can in the file.
const MOST: usize = 1 << 20;

/// How deep one may go: far more than the game's files do, and not so far
/// that reading one runs out of stack.
const DEEP: usize = 128;

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Byte(i8),
    Short(i16),
    Int(i32),
    Long(i64),
    Float(f32),
    Double(f64),
    Bytes(Vec<u8>),
    Text(String),
    List(Vec<Value>),
    /// In the order they came.
    Map(Vec<(String, Value)>),
    Ints(Vec<i32>),
    Longs(Vec<i64>),
}

impl Value {
    pub fn get(&self, name: &str) -> Option<&Value> {
        match self {
            Value::Map(all) => all.iter().find(|(key, _)| key == name).map(|(_, it)| it),
            _ => None,
        }
    }

    /// Puts `value` in a map, in place of the one there.
    pub fn set(&mut self, name: &str, value: Value) {
        let Value::Map(all) = self else { return };
        match all.iter_mut().find(|(key, _)| key == name) {
            Some((_, old)) => *old = value,
            None => all.push((name.to_owned(), value)),
        }
    }

    pub fn text(&self) -> Option<&str> {
        match self {
            Value::Text(text) => Some(text),
            _ => None,
        }
    }

    pub fn number(&self) -> Option<i64> {
        match *self {
            Value::Byte(it) => Some(it.into()),
            Value::Short(it) => Some(it.into()),
            Value::Int(it) => Some(it.into()),
            Value::Long(it) => Some(it),
            _ => None,
        }
    }

    fn kind(&self) -> u8 {
        match self {
            Value::Byte(_) => 1,
            Value::Short(_) => 2,
            Value::Int(_) => 3,
            Value::Long(_) => 4,
            Value::Float(_) => 5,
            Value::Double(_) => 6,
            Value::Bytes(_) => 7,
            Value::Text(_) => 8,
            Value::List(_) => 9,
            Value::Map(_) => 10,
            Value::Ints(_) => 11,
            Value::Longs(_) => 12,
        }
    }
}

/// The map a file holds.
pub fn read(bytes: &[u8]) -> Result<Value> {
    let mut reader = Reader(bytes, MOST);
    if reader.byte()? != 10 {
        return Err(damaged());
    }
    reader.text()?;
    reader.value(10, 0)
}

/// A file holding `value`, which is a map.
pub fn write(value: &Value) -> Vec<u8> {
    let mut out = vec![value.kind()];
    put_text(&mut out, "");
    put(&mut out, value);
    out
}

fn damaged() -> Error {
    Error::Damaged("game data".to_owned())
}

/// What's left to read, and how much more it may hold.
struct Reader<'a>(&'a [u8], usize);

impl Reader<'_> {
    fn take(&mut self, count: usize) -> Result<&[u8]> {
        let (taken, rest) = self.0.split_at_checked(count).ok_or_else(damaged)?;
        self.0 = rest;
        Ok(taken)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N]> {
        self.take(N)?.try_into().map_err(|_| damaged())
    }

    fn byte(&mut self) -> Result<u8> {
        Ok(self.array::<1>()?[0])
    }

    /// How many follow, each at least `size` long: never more than there's
    /// room for in what's left.
    fn count(&mut self, size: usize) -> Result<usize> {
        let count = i32::from_be_bytes(self.array()?).max(0);
        let count = usize::try_from(count).map_err(|_| damaged())?;
        match count.checked_mul(size) {
            Some(room) if room <= self.0.len() => Ok(count),
            _ => Err(damaged()),
        }
    }

    fn text(&mut self) -> Result<String> {
        let length = u16::from_be_bytes(self.array()?);
        Ok(from_java(self.take(length.into())?))
    }

    fn value(&mut self, kind: u8, deep: usize) -> Result<Value> {
        if deep > DEEP {
            return Err(damaged());
        }
        self.1 = self.1.checked_sub(1).ok_or_else(damaged)?;
        Ok(match kind {
            1 => Value::Byte(i8::from_be_bytes(self.array()?)),
            2 => Value::Short(i16::from_be_bytes(self.array()?)),
            3 => Value::Int(i32::from_be_bytes(self.array()?)),
            4 => Value::Long(i64::from_be_bytes(self.array()?)),
            5 => Value::Float(f32::from_be_bytes(self.array()?)),
            6 => Value::Double(f64::from_be_bytes(self.array()?)),
            7 => {
                let count = self.count(1)?;
                Value::Bytes(self.take(count)?.to_vec())
            }
            8 => Value::Text(self.text()?),
            9 => {
                let kind = self.byte()?;
                let count = self.count(usize::from(kind != 0))?;
                if kind == 0 {
                    return Ok(Value::List(Vec::new()));
                }
                let all = (0..count).map(|_| self.value(kind, deep + 1));
                Value::List(all.collect::<Result<_>>()?)
            }
            10 => {
                let mut all = Vec::new();
                loop {
                    let kind = self.byte()?;
                    if kind == 0 {
                        break Value::Map(all);
                    }
                    let name = self.text()?;
                    all.push((name, self.value(kind, deep + 1)?));
                }
            }
            11 => {
                let count = self.count(4)?;
                let all = (0..count).map(|_| Ok(i32::from_be_bytes(self.array()?)));
                Value::Ints(all.collect::<Result<_>>()?)
            }
            12 => {
                let count = self.count(8)?;
                let all = (0..count).map(|_| Ok(i64::from_be_bytes(self.array()?)));
                Value::Longs(all.collect::<Result<_>>()?)
            }
            _ => return Err(damaged()),
        })
    }
}

fn put(out: &mut Vec<u8>, value: &Value) {
    let count = |out: &mut Vec<u8>, count: usize| {
        out.extend(i32::try_from(count).unwrap_or(i32::MAX).to_be_bytes());
    };
    match value {
        Value::Byte(it) => out.extend(it.to_be_bytes()),
        Value::Short(it) => out.extend(it.to_be_bytes()),
        Value::Int(it) => out.extend(it.to_be_bytes()),
        Value::Long(it) => out.extend(it.to_be_bytes()),
        Value::Float(it) => out.extend(it.to_be_bytes()),
        Value::Double(it) => out.extend(it.to_be_bytes()),
        Value::Bytes(all) => {
            count(out, all.len());
            out.extend(all);
        }
        Value::Text(text) => put_text(out, text),
        Value::List(all) => {
            out.push(all.first().map_or(0, Value::kind));
            count(out, all.len());
            all.iter().for_each(|it| put(out, it));
        }
        Value::Map(all) => {
            for (name, it) in all {
                out.push(it.kind());
                put_text(out, name);
                put(out, it);
            }
            out.push(0);
        }
        Value::Ints(all) => {
            count(out, all.len());
            all.iter().for_each(|it| out.extend(it.to_be_bytes()));
        }
        Value::Longs(all) => {
            count(out, all.len());
            all.iter().for_each(|it| out.extend(it.to_be_bytes()));
        }
    }
}

fn put_text(out: &mut Vec<u8>, text: &str) {
    let mut java = to_java(text);
    // As long as one can be, and never cut within a letter: past that the
    // whole text is left out rather than damaged.
    if java.len() > usize::from(u16::MAX) {
        java.clear();
    }
    let length = u16::try_from(java.len()).unwrap_or(0);
    out.extend(length.to_be_bytes());
    out.extend(java);
}

/// Java's own kind of UTF-8: letters past the first 65,536 as two halves of
/// three bytes each, and nothing as two bytes.
fn to_java(text: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len());
    for unit in text.encode_utf16() {
        let low = |by: u16| u8::try_from((unit >> by) & 0x3f).unwrap_or(0) | 0x80;
        let high = |by: u16| u8::try_from(unit >> by).unwrap_or(0);
        match unit {
            1..=0x7f => out.push(high(0)),
            0 | 0x80..=0x7ff => out.extend([high(6) | 0xc0, low(0)]),
            _ => out.extend([high(12) | 0xe0, low(6), low(0)]),
        }
    }
    out
}

fn from_java(bytes: &[u8]) -> String {
    let mut units = Vec::with_capacity(bytes.len());
    let mut rest = bytes.iter().map(|byte| u16::from(*byte));
    while let Some(first) = rest.next() {
        let mut next = || rest.next().unwrap_or(0) & 0x3f;
        units.push(match first {
            0..=0x7f => first,
            0xc0..=0xdf => (first & 0x1f) << 6 | next(),
            0xe0..=0xef => (first & 0x0f) << 12 | next() << 6 | next(),
            _ => 0xfffd,
        });
    }
    String::from_utf16_lossy(&units)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A small file can't be made to fill the memory.
    #[test]
    fn holds_only_so_much() {
        let list = |count: u32| {
            let mut file = vec![10, 0, 0, 9, 0, 1, b'a', 1];
            file.extend(count.to_be_bytes());
            file.extend(vec![0; count as usize + 1]);
            file
        };
        assert!(read(&list(1000)).is_ok());
        assert!(read(&list(8 << 20)).is_err());
    }

    #[test]
    fn comes_back_as_it_was() {
        let value = Value::Map(vec![
            ("Émile 🐸".into(), Value::Text("a\0b 🐸 世界".into())),
            (
                "list".into(),
                Value::List(vec![Value::Int(-3), Value::Int(9)]),
            ),
            ("none".into(), Value::List(Vec::new())),
            ("bytes".into(), Value::Bytes(vec![1, 2, 255])),
            ("ints".into(), Value::Ints(vec![i32::MIN, 4])),
            ("longs".into(), Value::Longs(vec![i64::MAX])),
            ("double".into(), Value::Double(0.25)),
            ("in".into(), Value::Map(vec![("b".into(), Value::Byte(-1))])),
        ]);
        assert_eq!(read(&write(&value)).unwrap(), value);
    }

    #[test]
    fn damage_is_refused() {
        let whole = write(&Value::Map(vec![("a".into(), Value::Text("b".into()))]));
        for cut in 0..whole.len() {
            assert!(read(&whole[..cut]).is_err(), "{cut}");
        }
        // A list said to hold two billion.
        assert!(read(&[10, 0, 0, 9, 0, 0, 1, 0x7f, 0xff, 0xff, 0xff]).is_err());
        // Lists in lists without end.
        let mut deep = vec![10, 0, 0, 9, 0, 0];
        deep.extend([9, 0, 0, 0, 1].repeat(100_000));
        assert!(read(&deep).is_err());
    }
}
