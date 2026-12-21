//! `JSON.parse` with JavaScript semantics (IEEE-754 numbers, lone surrogate
//! escapes kept as UTF-16 code units, last duplicate key wins while keeping the
//! first position). Error wording is generic; the TOON oracle excludes malformed
//! JSON message text.

use super::value::{JsString, JsonValue, Val, normalize_value};
use crate::errors::ConvertError;
use crate::js_json::array_index;
use indexmap::IndexMap;

fn normalized_number(number: f64) -> Val {
    if number == 0.0 && number.is_sign_negative() {
        Val::Number(0.0)
    } else if !number.is_finite() {
        Val::Null
    } else {
        Val::Number(number)
    }
}

/// Fast byte-based `JSON.parse` + `normalizeValue` into `Val`.
///
/// Returns `None` for malformed JSON and for lonely surrogate escapes so the
/// original parser/normalizer reproduces their exact errors.
struct FastParser<'a> {
    text: &'a str,
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> FastParser<'a> {
    fn skip_ws(&mut self) {
        while let Some(b' ' | b'\t' | b'\n' | b'\r') = self.bytes.get(self.pos) {
            self.pos += 1;
        }
    }

    fn hex4(&mut self) -> Option<u16> {
        let mut value: u16 = 0;
        for _ in 0..4 {
            let byte = *self.bytes.get(self.pos)?;
            self.pos += 1;
            let digit = match byte {
                b'0'..=b'9' => byte - b'0',
                b'a'..=b'f' => byte - b'a' + 10,
                b'A'..=b'F' => byte - b'A' + 10,
                _ => return None,
            };
            value = (value << 4) | digit as u16;
        }
        Some(value)
    }

    fn parse_string(&mut self) -> Option<String> {
        if self.bytes.get(self.pos) != Some(&b'"') {
            return None;
        }
        self.pos += 1;
        let start = self.pos;
        let mut out: Option<String> = None;
        let mut chunk_start = start;
        loop {
            let &byte = self.bytes.get(self.pos)?;
            match byte {
                b'"' => {
                    let end = self.pos;
                    self.pos += 1;
                    return Some(match out {
                        Some(mut text) => {
                            text.push_str(&self.text[chunk_start..end]);
                            text
                        }
                        None => self.text[start..end].to_owned(),
                    });
                }
                b'\\' => {
                    let capacity = self.text.len().min(64);
                    let text = out.get_or_insert_with(|| String::with_capacity(capacity));
                    text.push_str(&self.text[chunk_start..self.pos]);
                    self.pos += 1;
                    let escape = *self.bytes.get(self.pos)?;
                    self.pos += 1;
                    match escape {
                        b'"' => text.push('"'),
                        b'\\' => text.push('\\'),
                        b'/' => text.push('/'),
                        b'b' => text.push('\u{08}'),
                        b'f' => text.push('\u{0c}'),
                        b'n' => text.push('\n'),
                        b'r' => text.push('\r'),
                        b't' => text.push('\t'),
                        b'u' => {
                            let unit = self.hex4()?;
                            let code = if (0xD800..=0xDBFF).contains(&unit) {
                                if self.bytes.get(self.pos) != Some(&b'\\')
                                    || self.bytes.get(self.pos + 1) != Some(&b'u')
                                {
                                    return None;
                                }
                                self.pos += 2;
                                let low = self.hex4()?;
                                if !(0xDC00..=0xDFFF).contains(&low) {
                                    return None;
                                }
                                0x10000 + (((unit - 0xD800) as u32) << 10) + ((low - 0xDC00) as u32)
                            } else if (0xDC00..=0xDFFF).contains(&unit) {
                                return None;
                            } else {
                                unit as u32
                            };
                            text.push(char::from_u32(code)?);
                        }
                        _ => return None,
                    }
                    chunk_start = self.pos;
                }
                0x00..=0x1F => return None,
                _ => self.pos += 1,
            }
        }
    }

    fn parse_number(&mut self) -> Option<Val> {
        let start = self.pos;
        let bytes = self.bytes;
        if bytes.get(self.pos) == Some(&b'-') {
            self.pos += 1;
        }
        match bytes.get(self.pos) {
            Some(b'0') => {
                self.pos += 1;
                if matches!(bytes.get(self.pos), Some(b'0'..=b'9')) {
                    return None;
                }
            }
            Some(b'1'..=b'9') => {
                self.pos += 1;
                while matches!(bytes.get(self.pos), Some(b'0'..=b'9')) {
                    self.pos += 1;
                }
            }
            _ => return None,
        }
        if bytes.get(self.pos) == Some(&b'.') {
            self.pos += 1;
            let digits_start = self.pos;
            while matches!(bytes.get(self.pos), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
            if self.pos == digits_start {
                return None;
            }
        }
        if matches!(bytes.get(self.pos), Some(b'e') | Some(b'E')) {
            self.pos += 1;
            if matches!(bytes.get(self.pos), Some(b'+') | Some(b'-')) {
                self.pos += 1;
            }
            let digits_start = self.pos;
            while matches!(bytes.get(self.pos), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
            if self.pos == digits_start {
                return None;
            }
        }
        let number: f64 = self.text[start..self.pos].parse().ok()?;
        Some(normalized_number(number))
    }

    fn parse_array(&mut self) -> Option<Val> {
        self.pos += 1;
        let mut items = Vec::new();
        self.skip_ws();
        if self.bytes.get(self.pos) == Some(&b']') {
            self.pos += 1;
            return Some(Val::Array(items));
        }
        loop {
            items.push(self.parse_value()?);
            self.skip_ws();
            match self.bytes.get(self.pos) {
                Some(b',') => self.pos += 1,
                Some(b']') => {
                    self.pos += 1;
                    return Some(Val::Array(items));
                }
                _ => return None,
            }
        }
    }

    fn parse_object(&mut self) -> Option<Val> {
        self.pos += 1;
        let mut map: IndexMap<String, Val> = IndexMap::new();
        self.skip_ws();
        if self.bytes.get(self.pos) == Some(&b'}') {
            self.pos += 1;
            return Some(Val::Object(map));
        }
        let mut has_index_keys = false;
        loop {
            self.skip_ws();
            if self.bytes.get(self.pos) != Some(&b'"') {
                return None;
            }
            let key = self.parse_string()?;
            if !has_index_keys && array_index(&key).is_some() {
                has_index_keys = true;
            }
            self.skip_ws();
            if self.bytes.get(self.pos) != Some(&b':') {
                return None;
            }
            self.pos += 1;
            let value = self.parse_value()?;
            map.insert(key, value);
            self.skip_ws();
            match self.bytes.get(self.pos) {
                Some(b',') => self.pos += 1,
                Some(b'}') => {
                    self.pos += 1;
                    break;
                }
                _ => return None,
            }
        }
        if has_index_keys {
            let mut indices: Vec<(u64, String, Val)> = Vec::new();
            let mut strings: Vec<(String, Val)> = Vec::new();
            for (key, value) in map {
                match array_index(&key) {
                    Some(index) => indices.push((index, key, value)),
                    None => strings.push((key, value)),
                }
            }
            indices.sort_by_key(|(index, _, _)| *index);
            let mut ordered = IndexMap::with_capacity(indices.len() + strings.len());
            for (_, key, value) in indices {
                ordered.insert(key, value);
            }
            for (key, value) in strings {
                ordered.insert(key, value);
            }
            map = ordered;
        }
        Some(Val::Object(map))
    }

    fn parse_value(&mut self) -> Option<Val> {
        self.skip_ws();
        match *self.bytes.get(self.pos)? {
            b'{' => self.parse_object(),
            b'[' => self.parse_array(),
            b'"' => self.parse_string().map(Val::String),
            b't' => {
                if self.bytes[self.pos..].starts_with(b"true") {
                    self.pos += 4;
                    Some(Val::Bool(true))
                } else {
                    None
                }
            }
            b'f' => {
                if self.bytes[self.pos..].starts_with(b"false") {
                    self.pos += 5;
                    Some(Val::Bool(false))
                } else {
                    None
                }
            }
            b'n' => {
                if self.bytes[self.pos..].starts_with(b"null") {
                    self.pos += 4;
                    Some(Val::Null)
                } else {
                    None
                }
            }
            b'-' | b'0'..=b'9' => self.parse_number(),
            _ => None,
        }
    }

    fn parse(mut self) -> Option<Val> {
        self.skip_ws();
        let value = self.parse_value()?;
        self.skip_ws();
        (self.pos == self.bytes.len()).then_some(value)
    }
}

/// `JSON.parse` followed by `normalizeValue`; uses the fast direct path when
/// possible and falls back to the reference parser for malformed input or
/// lonely surrogate escapes.
pub(super) fn parse_json_normalized(text: &str) -> Result<Val, ConvertError> {
    let fast = FastParser {
        text,
        bytes: text.as_bytes(),
        pos: 0,
    };
    if let Some(value) = fast.parse() {
        return Ok(value);
    }
    let json_value = parse_json(text)?;
    normalize_value(&json_value)
}

pub(super) fn parse_json(text: &str) -> Result<JsonValue, ConvertError> {
    let chars: Vec<char> = text.chars().collect();
    let mut parser = Parser { chars, pos: 0 };
    parser.skip_whitespace();
    let value = parser.parse_value()?;
    parser.skip_whitespace();
    if parser.pos != parser.chars.len() {
        return Err(parser.error());
    }
    Ok(value)
}

struct Parser {
    chars: Vec<char>,
    pos: usize,
}

impl Parser {
    fn error(&self) -> ConvertError {
        ConvertError::syntax_error(format!("Unexpected token in JSON at position {}", self.pos))
    }

    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn bump(&mut self) -> Option<char> {
        let ch = self.peek()?;
        self.pos += 1;
        Some(ch)
    }

    fn skip_whitespace(&mut self) {
        while let Some(ch) = self.peek() {
            if matches!(ch, ' ' | '\t' | '\n' | '\r') {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn expect_literal(&mut self, literal: &str) -> Result<(), ConvertError> {
        for expected in literal.chars() {
            if self.bump() != Some(expected) {
                return Err(self.error());
            }
        }
        Ok(())
    }

    fn parse_value(&mut self) -> Result<JsonValue, ConvertError> {
        match self.peek() {
            Some('n') => {
                self.expect_literal("null")?;
                Ok(JsonValue::Null)
            }
            Some('t') => {
                self.expect_literal("true")?;
                Ok(JsonValue::Bool(true))
            }
            Some('f') => {
                self.expect_literal("false")?;
                Ok(JsonValue::Bool(false))
            }
            Some('"') => Ok(JsonValue::String(self.parse_string()?)),
            Some('[') => self.parse_array(),
            Some('{') => self.parse_object(),
            Some('-' | '0'..='9') => self.parse_number(),
            _ => Err(self.error()),
        }
    }

    fn parse_number(&mut self) -> Result<JsonValue, ConvertError> {
        let start = self.pos;
        if self.peek() == Some('-') {
            self.pos += 1;
        }
        match self.peek() {
            Some('0') => {
                self.pos += 1;
                if matches!(self.peek(), Some('0'..='9')) {
                    return Err(self.error());
                }
            }
            Some('1'..='9') => {
                while matches!(self.peek(), Some('0'..='9')) {
                    self.pos += 1;
                }
            }
            _ => return Err(self.error()),
        }
        if self.peek() == Some('.') {
            self.pos += 1;
            let digits_start = self.pos;
            while matches!(self.peek(), Some('0'..='9')) {
                self.pos += 1;
            }
            if self.pos == digits_start {
                return Err(self.error());
            }
        }
        if matches!(self.peek(), Some('e' | 'E')) {
            self.pos += 1;
            if matches!(self.peek(), Some('+' | '-')) {
                self.pos += 1;
            }
            let digits_start = self.pos;
            while matches!(self.peek(), Some('0'..='9')) {
                self.pos += 1;
            }
            if self.pos == digits_start {
                return Err(self.error());
            }
        }
        let text: String = self.chars[start..self.pos].iter().collect();
        let number: f64 = text.parse().map_err(|_| self.error())?;
        Ok(JsonValue::Number(number))
    }

    fn parse_string(&mut self) -> Result<JsString, ConvertError> {
        if self.bump() != Some('"') {
            return Err(self.error());
        }
        let mut units: Vec<u16> = Vec::new();
        loop {
            let ch = self.bump().ok_or_else(|| self.error())?;
            match ch {
                '"' => return Ok(JsString::from_units(units)),
                '\\' => {
                    let escaped = self.bump().ok_or_else(|| self.error())?;
                    match escaped {
                        '"' => units.push(0x22),
                        '\\' => units.push(0x5C),
                        '/' => units.push(0x2F),
                        'b' => units.push(0x08),
                        'f' => units.push(0x0C),
                        'n' => units.push(0x0A),
                        'r' => units.push(0x0D),
                        't' => units.push(0x09),
                        'u' => {
                            let mut code: u16 = 0;
                            for _ in 0..4 {
                                let digit = self.bump().ok_or_else(|| self.error())?;
                                let value = digit.to_digit(16).ok_or_else(|| self.error())?;
                                code = (code << 4) | value as u16;
                            }
                            units.push(code);
                        }
                        _ => return Err(self.error()),
                    }
                }
                c if (c as u32) <= 0x1F => return Err(self.error()),
                c => {
                    let mut buffer = [0u16; 2];
                    for unit in c.encode_utf16(&mut buffer) {
                        units.push(*unit);
                    }
                }
            }
        }
    }

    fn parse_array(&mut self) -> Result<JsonValue, ConvertError> {
        self.bump();
        let mut items = Vec::new();
        self.skip_whitespace();
        if self.peek() == Some(']') {
            self.bump();
            return Ok(JsonValue::Array(items));
        }
        loop {
            self.skip_whitespace();
            items.push(self.parse_value()?);
            self.skip_whitespace();
            match self.bump() {
                Some(',') => continue,
                Some(']') => return Ok(JsonValue::Array(items)),
                _ => return Err(self.error()),
            }
        }
    }

    fn parse_object(&mut self) -> Result<JsonValue, ConvertError> {
        self.bump();
        let mut map: IndexMap<JsString, JsonValue> = IndexMap::new();
        self.skip_whitespace();
        if self.peek() == Some('}') {
            self.bump();
            return Ok(JsonValue::Object(map));
        }
        loop {
            self.skip_whitespace();
            if self.peek() != Some('"') {
                return Err(self.error());
            }
            let key = self.parse_string()?;
            self.skip_whitespace();
            if self.bump() != Some(':') {
                return Err(self.error());
            }
            self.skip_whitespace();
            let value = self.parse_value()?;
            map.insert(key, value);
            self.skip_whitespace();
            match self.bump() {
                Some(',') => continue,
                Some('}') => return Ok(JsonValue::Object(map)),
                _ => return Err(self.error()),
            }
        }
    }
}
