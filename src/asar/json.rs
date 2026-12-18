//! A small JSON reader for Electron ASAR headers and `package.json`.
//!
//! ASAR index files are plain JSON. chai has no JSON dependency, and the
//! metadata needed here is only a handful of object fields, so a strict
//! recursive-descent parser keeps the tree small and rejects malformed input
//! instead of guessing.

use std::collections::BTreeMap;

/// The largest JSON nesting accepted from an archive header.
const MAX_DEPTH: usize = 128;

/// One parsed JSON value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Json {
    Null,
    Bool(bool),
    Number(String),
    String(String),
    Array(Vec<Json>),
    Object(BTreeMap<String, Json>),
}

impl Json {
    /// Looks up a key on an object.
    pub(super) fn get(&self, key: &str) -> Option<&Self> {
        match self {
            Self::Object(fields) => fields.get(key),
            _ => None,
        }
    }

    /// Returns the string value, if this is a string.
    pub(super) fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(value) => Some(value),
            _ => None,
        }
    }

    /// Returns the boolean value, if this is a boolean.
    pub(super) fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(value) => Some(*value),
            _ => None,
        }
    }

    /// Returns a non-negative integer from a number or a numeric string.
    pub(super) fn as_u64(&self) -> Option<u64> {
        match self {
            Self::Number(text) | Self::String(text) => text.parse().ok(),
            _ => None,
        }
    }

    /// True when this value is an object containing the key.
    pub(super) fn has(&self, key: &str) -> bool {
        self.get(key).is_some()
    }
}

/// Parses one complete JSON document from UTF-8 bytes.
pub(super) fn parse(bytes: &[u8]) -> Result<Json, String> {
    let text = std::str::from_utf8(bytes).map_err(|_| "ASAR JSON is not UTF-8".to_owned())?;
    let mut parser = Parser::new(text.as_bytes());
    let value = parser.value()?;
    parser.whitespace();
    if parser.position != parser.bytes.len() {
        return Err("trailing data after ASAR JSON value".to_owned());
    }
    Ok(value)
}

struct Parser<'a> {
    bytes: &'a [u8],
    position: usize,
}

impl<'a> Parser<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, position: 0 }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.position).copied()
    }

    fn bump(&mut self) -> Option<u8> {
        let byte = self.peek()?;
        self.position += 1;
        Some(byte)
    }

    fn whitespace(&mut self) {
        while self
            .peek()
            .is_some_and(|byte| matches!(byte, b' ' | b'\t' | b'\r' | b'\n'))
        {
            self.position += 1;
        }
    }

    fn literal(&mut self, word: &[u8]) -> Result<(), String> {
        if self.bytes.get(self.position..self.position + word.len()) != Some(word) {
            return Err("invalid ASAR JSON literal".to_owned());
        }
        self.position += word.len();
        Ok(())
    }

    fn value(&mut self) -> Result<Json, String> {
        self.value_at(0)
    }

    fn value_at(&mut self, depth: usize) -> Result<Json, String> {
        if depth > MAX_DEPTH {
            return Err("ASAR JSON nesting is too deep".to_owned());
        }
        self.whitespace();
        match self.peek() {
            Some(b'{') => self.object(depth),
            Some(b'[') => self.array(depth),
            Some(b'"') => Ok(Json::String(self.string()?)),
            Some(b't') => {
                self.literal(b"true")?;
                Ok(Json::Bool(true))
            }
            Some(b'f') => {
                self.literal(b"false")?;
                Ok(Json::Bool(false))
            }
            Some(b'n') => {
                self.literal(b"null")?;
                Ok(Json::Null)
            }
            Some(byte) if byte == b'-' || byte.is_ascii_digit() => self.number(),
            _ => Err("unexpected ASAR JSON value".to_owned()),
        }
    }

    fn object(&mut self, depth: usize) -> Result<Json, String> {
        self.bump();
        let mut fields = BTreeMap::new();
        self.whitespace();
        if self.peek() == Some(b'}') {
            self.position += 1;
            return Ok(Json::Object(fields));
        }
        loop {
            self.whitespace();
            if self.peek() != Some(b'"') {
                return Err("ASAR JSON object key must be a string".to_owned());
            }
            let key = self.string()?;
            self.whitespace();
            if self.bump() != Some(b':') {
                return Err("ASAR JSON object is missing ':'".to_owned());
            }
            let value = self.value_at(depth + 1)?;
            fields.insert(key, value);
            self.whitespace();
            match self.bump() {
                Some(b',') => {}
                Some(b'}') => return Ok(Json::Object(fields)),
                _ => return Err("ASAR JSON object is not closed".to_owned()),
            }
        }
    }

    fn array(&mut self, depth: usize) -> Result<Json, String> {
        self.bump();
        let mut values = Vec::new();
        self.whitespace();
        if self.peek() == Some(b']') {
            self.position += 1;
            return Ok(Json::Array(values));
        }
        loop {
            values.push(self.value_at(depth + 1)?);
            self.whitespace();
            match self.bump() {
                Some(b',') => {}
                Some(b']') => return Ok(Json::Array(values)),
                _ => return Err("ASAR JSON array is not closed".to_owned()),
            }
        }
    }

    fn string(&mut self) -> Result<String, String> {
        if self.bump() != Some(b'"') {
            return Err("ASAR JSON string must start with a quote".to_owned());
        }
        let mut output = String::new();
        loop {
            let byte = self
                .bump()
                .ok_or_else(|| "unterminated ASAR JSON string".to_owned())?;
            match byte {
                b'"' => return Ok(output),
                b'\\' => output.push(self.escape()?),
                0..=0x1f => return Err("control byte in ASAR JSON string".to_owned()),
                0x20..=0x7f => output.push(char::from(byte)),
                _ => {
                    let width = utf8_width(byte);
                    let start = self.position - 1;
                    let end = start + width;
                    let rest = self
                        .bytes
                        .get(start..end)
                        .ok_or_else(|| "incomplete UTF-8 in ASAR JSON string".to_owned())?;
                    let text = std::str::from_utf8(rest)
                        .map_err(|_| "invalid UTF-8 in ASAR JSON string".to_owned())?;
                    output.push_str(text);
                    self.position = end;
                }
            }
        }
    }

    fn escape(&mut self) -> Result<char, String> {
        match self.bump() {
            Some(b'"') => Ok('"'),
            Some(b'\\') => Ok('\\'),
            Some(b'/') => Ok('/'),
            Some(b'b') => Ok('\u{0008}'),
            Some(b'f') => Ok('\u{000c}'),
            Some(b'n') => Ok('\n'),
            Some(b'r') => Ok('\r'),
            Some(b't') => Ok('\t'),
            Some(b'u') => {
                let code = self.hex4()?;
                char::from_u32(code).ok_or_else(|| "unsupported JSON surrogate".to_owned())
            }
            _ => Err("invalid escape in ASAR JSON string".to_owned()),
        }
    }

    fn hex4(&mut self) -> Result<u32, String> {
        let mut value = 0_u32;
        for _ in 0..4 {
            let byte = self
                .bump()
                .ok_or_else(|| "short unicode escape in ASAR JSON".to_owned())?;
            let digit = match byte {
                b'0'..=b'9' => byte - b'0',
                b'a'..=b'f' => byte - b'a' + 10,
                b'A'..=b'F' => byte - b'A' + 10,
                _ => return Err("invalid unicode escape in ASAR JSON".to_owned()),
            };
            value = value * 16 + u32::from(digit);
        }
        Ok(value)
    }

    fn number(&mut self) -> Result<Json, String> {
        let start = self.position;
        if self.peek() == Some(b'-') {
            self.position += 1;
        }
        let digits_start = self.position;
        while self.peek().is_some_and(|byte| byte.is_ascii_digit()) {
            self.position += 1;
        }
        if self.position == digits_start {
            return Err("invalid number in ASAR JSON".to_owned());
        }
        while self
            .peek()
            .is_some_and(|byte| matches!(byte, b'.' | b'e' | b'E' | b'+' | b'-' | b'0'..=b'9'))
        {
            self.position += 1;
        }
        let text = std::str::from_utf8(&self.bytes[start..self.position])
            .map_err(|_| "invalid number in ASAR JSON".to_owned())?;
        Ok(Json::Number(text.to_owned()))
    }
}

fn utf8_width(lead: u8) -> usize {
    match lead {
        0xc0..=0xdf => 2,
        0xe0..=0xef => 3,
        0xf0..=0xf7 => 4,
        _ => 1,
    }
}
