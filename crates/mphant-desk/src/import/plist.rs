//! Property lists, in which the terminals of a Mac keep their settings: the
//! binary ones of macOS and those written as XML.

/// How much one list can come to: an object may be named by many, and stands
/// here once for each.
const MOST: usize = 64 << 20;
const DEEPEST: usize = 64;

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Dict(Vec<(String, Value)>),
    Array(Vec<Value>),
    Text(String),
    Number(f64),
    Bool(bool),
    Data(Vec<u8>),
    /// The place of an object in an archive.
    Uid(usize),
}

impl Value {
    pub fn get(&self, key: &str) -> Option<&Self> {
        match self {
            Self::Dict(all) => all.iter().find(|(name, _)| name == key).map(|(_, v)| v),
            _ => None,
        }
    }

    pub fn text(&self) -> Option<&str> {
        match self {
            Self::Text(text) => Some(text),
            _ => None,
        }
    }

    pub fn number(&self) -> Option<f64> {
        match self {
            Self::Number(number) => Some(*number),
            Self::Bool(on) => Some(f64::from(u8::from(*on))),
            // `defaults write` leaves some so.
            Self::Text(text) => text.trim().parse().ok(),
            _ => None,
        }
    }

    pub fn on(&self) -> Option<bool> {
        self.number().map(|number| number != 0.0)
    }

    pub fn array(&self) -> &[Self] {
        match self {
            Self::Array(all) => all,
            _ => &[],
        }
    }
}

pub fn read(bytes: &[u8]) -> Option<Value> {
    if bytes.starts_with(b"bplist00") {
        return Binary::new(bytes)?.value();
    }
    let text = std::str::from_utf8(bytes).ok()?;
    let is_list = text
        .trim_start_matches('\u{feff}')
        .trim_start()
        .starts_with('<');
    if !is_list || !text.contains("<plist") {
        return None;
    }
    Xml {
        rest: &text[text.find("<plist")?..],
        left: MOST,
    }
    .list()
}

/// What `NSKeyedArchiver` made of one object: the object, and what is in it by
/// name.
pub struct Archive(Value);

impl Archive {
    pub fn read(bytes: &[u8]) -> Option<Self> {
        read(bytes).map(Self)
    }

    fn follow<'a>(&'a self, value: &'a Value) -> Option<&'a Value> {
        match value {
            Value::Uid(at) => self.0.get("$objects")?.array().get(*at),
            value => Some(value),
        }
    }

    /// Something of the object that was archived.
    pub fn get(&self, key: &str) -> Option<&Value> {
        let root = self.follow(self.0.get("$top")?.get("root")?)?;
        self.follow(root.get(key)?)
    }
}

struct Binary<'a> {
    bytes: &'a [u8],
    /// Where each object begins.
    offsets: &'a [u8],
    offset_size: usize,
    name_size: usize,
    top: usize,
    left: usize,
}

fn number(bytes: &[u8]) -> Option<usize> {
    if bytes.is_empty() || bytes.len() > 8 {
        return None;
    }
    let all = bytes.iter();
    let value = all.fold(0_u64, |all, byte| (all << 8) | u64::from(*byte));
    value.try_into().ok()
}

impl<'a> Binary<'a> {
    fn new(bytes: &'a [u8]) -> Option<Self> {
        let trailer = bytes.get(bytes.len().checked_sub(32)?..)?;
        let offset_size = usize::from(trailer[6]);
        let count = number(&trailer[8..16])?;
        let from = number(&trailer[24..32])?;
        let length = count.checked_mul(offset_size)?;
        Some(Self {
            bytes,
            offsets: bytes.get(from..from.checked_add(length)?)?,
            offset_size,
            name_size: usize::from(trailer[7]),
            top: number(&trailer[16..24])?,
            left: MOST,
        })
    }

    fn value(mut self) -> Option<Value> {
        self.object(self.top, 0)
    }

    fn spend(&mut self, size: usize) -> Option<()> {
        self.left = self.left.checked_sub(size.checked_add(16)?)?;
        Some(())
    }

    fn object(&mut self, index: usize, depth: usize) -> Option<Value> {
        if depth > DEEPEST {
            return None;
        }
        let bytes = self.bytes;
        let from = index.checked_mul(self.offset_size)?;
        let at = number(
            self.offsets
                .get(from..from.checked_add(self.offset_size)?)?,
        )?;
        let rest = bytes.get(at..)?;
        let (&marker, rest) = rest.split_first()?;
        let (kind, low) = (marker >> 4, usize::from(marker & 0xF));
        // More than fourteen have their count behind the marker.
        let (count, rest) = if matches!(kind, 4..=6 | 0xA..=0xD) && low == 0xF {
            let (&size, rest) = rest.split_first()?;
            let size = 1_usize << (size & 0x7);
            (number(rest.get(..size)?)?, rest.get(size..)?)
        } else {
            (low, rest)
        };
        self.spend(match kind {
            4 | 5 => count,
            6 => count.checked_mul(2)?,
            _ => 0,
        })?;
        Some(match kind {
            0 if low == 8 || low == 9 => Value::Bool(low == 9),
            1 => {
                let size = 1 << low.min(8);
                // Those of eight bytes can be below zero; longer ones are none
                // anybody means.
                let bytes = rest.get(..size)?;
                match <[u8; 8]>::try_from(bytes) {
                    Ok(eight) => Value::Number(i64::from_be_bytes(eight) as f64),
                    Err(_) => Value::Number(number(bytes)? as f64),
                }
            }
            2 if low == 2 => {
                Value::Number(f32::from_be_bytes(rest.get(..4)?.try_into().ok()?).into())
            }
            // A date is a number, too.
            2 | 3 if low == 3 => Value::Number(f64::from_be_bytes(rest.get(..8)?.try_into().ok()?)),
            4 => Value::Data(rest.get(..count)?.to_vec()),
            5 => Value::Text(String::from_utf8_lossy(rest.get(..count)?).into_owned()),
            6 => {
                let units = rest.get(..count.checked_mul(2)?)?;
                let (units, _) = units.as_chunks::<2>();
                let units: Vec<u16> = units.iter().map(|u| u16::from_be_bytes(*u)).collect();
                Value::Text(String::from_utf16_lossy(&units))
            }
            8 => Value::Uid(number(rest.get(..low + 1)?)?),
            0xA | 0xC => Value::Array(self.all(rest, count, depth)?),
            0xD => {
                let size = count.checked_mul(self.name_size)?;
                let keys = self.all(rest, count, depth)?;
                let values = self.all(rest.get(size..)?, count, depth)?;
                let keys = keys.into_iter().map(|key| match key {
                    Value::Text(key) => key,
                    _ => String::new(),
                });
                Value::Dict(keys.zip(values).collect())
            }
            _ => return None,
        })
    }

    /// The objects named one after another.
    fn all(&mut self, names: &[u8], count: usize, depth: usize) -> Option<Vec<Value>> {
        if self.name_size == 0 {
            return None;
        }
        let names = names.get(..count.checked_mul(self.name_size)?)?;
        let names = names.chunks_exact(self.name_size);
        names
            .map(|name| self.object(number(name)?, depth + 1))
            .collect()
    }
}

struct Xml<'a> {
    rest: &'a str,
    left: usize,
}

/// A piece of XML.
enum Tag<'a> {
    Open(&'a str),
    Close,
    /// Opened and closed in one.
    Empty(&'a str),
}

impl<'a> Xml<'a> {
    fn list(mut self) -> Option<Value> {
        self.tag()?;
        let tag = self.tag()?;
        self.value(tag, 0)
    }

    /// The next tag, past text and comments.
    fn tag(&mut self) -> Option<Tag<'a>> {
        loop {
            let rest = &self.rest[self.rest.find('<')?..];
            if let Some(comment) = rest.strip_prefix("<!--") {
                self.rest = &comment[comment.find("-->")? + 3..];
                continue;
            }
            let end = rest.find('>')?;
            let tag = &rest[1..end];
            self.rest = &rest[end + 1..];
            if tag.starts_with('/') {
                return Some(Tag::Close);
            }
            let name = tag.split([' ', '\t', '\n', '\r', '/']).next()?;
            return Some(if tag.ends_with('/') {
                Tag::Empty(name)
            } else {
                Tag::Open(name)
            });
        }
    }

    /// What stands before the next tag, which closes this one.
    fn text(&mut self) -> Option<String> {
        let end = self.rest.find('<')?;
        let text = &self.rest[..end];
        self.left = self.left.checked_sub(text.len())?;
        self.rest = &self.rest[end..];
        self.tag()?;
        Some(unescaped(text))
    }

    fn value(&mut self, tag: Tag, depth: usize) -> Option<Value> {
        self.left = self.left.checked_sub(16)?;
        if depth > DEEPEST {
            return None;
        }
        Some(match tag {
            Tag::Empty("true") => Value::Bool(true),
            Tag::Empty("false") => Value::Bool(false),
            Tag::Empty("dict") => Value::Dict(Vec::new()),
            Tag::Empty("array") => Value::Array(Vec::new()),
            Tag::Empty("data") => Value::Data(Vec::new()),
            Tag::Empty(_) => Value::Text(String::new()),
            Tag::Open("true" | "false") => {
                self.tag()?;
                Value::Bool(matches!(tag, Tag::Open("true")))
            }
            Tag::Open("integer" | "real") => Value::Number(self.text()?.trim().parse().ok()?),
            Tag::Open("data") => Value::Data(from_base64(&self.text()?)?),
            Tag::Open("array") => {
                let mut all = Vec::new();
                loop {
                    match self.tag()? {
                        Tag::Close => break Value::Array(all),
                        tag => all.push(self.value(tag, depth + 1)?),
                    }
                }
            }
            Tag::Open("dict") => {
                let mut all = Vec::new();
                loop {
                    let key = match self.tag()? {
                        Tag::Close => break Value::Dict(all),
                        Tag::Open(_) => self.text()?,
                        Tag::Empty(_) => String::new(),
                    };
                    let tag = self.tag()?;
                    all.push((key, self.value(tag, depth + 1)?));
                }
            }
            Tag::Open(_) => Value::Text(self.text()?),
            Tag::Close => return None,
        })
    }
}

fn unescaped(text: &str) -> String {
    let mut plain = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        plain.push_str(&rest[..at]);
        rest = &rest[at..];
        let end = rest.find(';').filter(|end| *end < 12);
        let name = end.map(|end| &rest[1..end]);
        let c = name.and_then(|name| match name {
            "lt" => Some('<'),
            "gt" => Some('>'),
            "amp" => Some('&'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            name => {
                let number = name.strip_prefix('#')?;
                let code = match number.strip_prefix('x') {
                    Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                    None => number.parse().ok()?,
                };
                char::from_u32(code)
            }
        });
        plain.push(c.unwrap_or('&'));
        rest = &rest[c.and(end).map_or(1, |end| end + 1)..];
    }
    plain.push_str(rest);
    plain
}

fn from_base64(text: &str) -> Option<Vec<u8>> {
    let mut bytes = Vec::with_capacity(text.len() / 4 * 3);
    let (mut bits, mut count) = (0_u32, 0);
    for byte in text.bytes().filter(|byte| !byte.is_ascii_whitespace()) {
        let six = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => break,
            _ => return None,
        };
        bits = (bits << 6) | u32::from(six);
        count += 6;
        if count >= 8 {
            count -= 8;
            bytes.push((bits >> count) as u8);
        }
    }
    Some(bytes)
}
