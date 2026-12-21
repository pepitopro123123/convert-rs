//! Streaming fast paths for the BSON handler.
//!
//! Both directions return `None` for anything outside the common JSON-compatible
//! subset (escapes, ignored/`$` keys, duplicate or array-index keys, exotic BSON
//! types, malformed input) so the original DOM implementation reproduces the
//! exact result and error messages.

use crate::js_json::{array_index, push_js_number, push_json_quote};

const BSON_DATA_NUMBER: u8 = 1;
const BSON_DATA_STRING: u8 = 2;
const BSON_DATA_OBJECT: u8 = 3;
const BSON_DATA_ARRAY: u8 = 4;
const BSON_DATA_BOOL: u8 = 8;
const BSON_DATA_NULL: u8 = 10;
const BSON_DATA_INT: u8 = 16;

// ---------------------------------------------------------------------------
// JSON -> BSON
// ---------------------------------------------------------------------------

#[derive(Clone, Copy)]
enum ElementKey<'a> {
    Named(&'a str),
    Index(usize),
}

fn write_element_key(out: &mut Vec<u8>, key: ElementKey<'_>) {
    match key {
        ElementKey::Named(key) => {
            out.extend_from_slice(key.as_bytes());
            out.push(0);
        }
        ElementKey::Index(index) => {
            let mut buffer = [0u8; 20];
            let mut position = buffer.len();
            let mut magnitude = index;
            loop {
                position -= 1;
                buffer[position] = b'0' + (magnitude % 10) as u8;
                magnitude /= 10;
                if magnitude == 0 {
                    break;
                }
            }
            out.extend_from_slice(&buffer[position..]);
            out.push(0);
        }
    }
}

fn write_number_element(out: &mut Vec<u8>, key: ElementKey<'_>, number: f64) {
    let is_negative_zero = number == 0.0 && number.is_sign_negative();
    let is_safe_integer =
        number.is_finite() && number.fract() == 0.0 && number.abs() <= 9_007_199_254_740_991.0;
    if !is_negative_zero
        && is_safe_integer
        && number <= 2_147_483_647.0
        && number >= -2_147_483_648.0
    {
        out.push(BSON_DATA_INT);
        write_element_key(out, key);
        out.extend_from_slice(&(number as i32).to_le_bytes());
    } else {
        out.push(BSON_DATA_NUMBER);
        write_element_key(out, key);
        out.extend_from_slice(&number.to_le_bytes());
    }
}

fn patch_document_size(out: &mut Vec<u8>, start: usize) {
    let size = (out.len() - start) as i32;
    out[start..start + 4].copy_from_slice(&size.to_le_bytes());
}

struct JsonToBson<'a> {
    text: &'a str,
    bytes: &'a [u8],
    pos: usize,
    seen_keys: Vec<&'a str>,
}

impl<'a> JsonToBson<'a> {
    fn skip_ws(&mut self) {
        while let Some(b' ' | b'\t' | b'\n' | b'\r') = self.bytes.get(self.pos) {
            self.pos += 1;
        }
    }

    /// Parses a JSON string containing no escapes or control characters.
    fn parse_plain_string(&mut self) -> Option<&'a str> {
        let text = self.text;
        let bytes = self.bytes;
        if bytes.get(self.pos) != Some(&b'"') {
            return None;
        }
        self.pos += 1;
        let start = self.pos;
        loop {
            let &byte = bytes.get(self.pos)?;
            if byte == b'"' {
                let value = &text[start..self.pos];
                self.pos += 1;
                return Some(value);
            }
            if byte == b'\\' || byte < 0x20 {
                return None;
            }
            self.pos += 1;
        }
    }

    fn parse_number(&mut self) -> Option<f64> {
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
        self.text[start..self.pos].parse::<f64>().ok()
    }

    fn parse_object(&mut self, out: &mut Vec<u8>) -> Option<()> {
        let start = out.len();
        self.pos += 1; // '{'
        out.extend_from_slice(&[0; 4]);
        self.skip_ws();
        if self.bytes.get(self.pos) == Some(&b'}') {
            self.pos += 1;
            out.push(0);
            patch_document_size(out, start);
            return Some(());
        }
        let mark = self.seen_keys.len();
        loop {
            self.skip_ws();
            let key = self.parse_plain_string()?;
            if matches!(key, "$db" | "$ref" | "$id" | "$clusterTime")
                || key.contains('\0')
                || array_index(key).is_some()
                || self.seen_keys[mark..].contains(&key)
            {
                return None;
            }
            self.seen_keys.push(key);
            self.skip_ws();
            if self.bytes.get(self.pos) != Some(&b':') {
                return None;
            }
            self.pos += 1;
            self.write_element(ElementKey::Named(key), out)?;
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
        self.seen_keys.truncate(mark);
        out.push(0);
        patch_document_size(out, start);
        Some(())
    }

    fn parse_array(&mut self, out: &mut Vec<u8>) -> Option<()> {
        let start = out.len();
        self.pos += 1; // '['
        out.extend_from_slice(&[0; 4]);
        self.skip_ws();
        if self.bytes.get(self.pos) == Some(&b']') {
            self.pos += 1;
            out.push(0);
            patch_document_size(out, start);
            return Some(());
        }
        let mut index = 0usize;
        loop {
            self.write_element(ElementKey::Index(index), out)?;
            index = index.checked_add(1)?;
            self.skip_ws();
            match self.bytes.get(self.pos) {
                Some(b',') => self.pos += 1,
                Some(b']') => {
                    self.pos += 1;
                    break;
                }
                _ => return None,
            }
        }
        out.push(0);
        patch_document_size(out, start);
        Some(())
    }

    fn write_element(&mut self, key: ElementKey<'a>, out: &mut Vec<u8>) -> Option<()> {
        self.skip_ws();
        let byte = *self.bytes.get(self.pos)?;
        match byte {
            b'{' => {
                out.push(BSON_DATA_OBJECT);
                write_element_key(out, key);
                self.parse_object(out)?;
            }
            b'[' => {
                out.push(BSON_DATA_ARRAY);
                write_element_key(out, key);
                self.parse_array(out)?;
            }
            b'"' => {
                let text = self.parse_plain_string()?;
                out.push(BSON_DATA_STRING);
                write_element_key(out, key);
                out.extend_from_slice(&((text.len() + 1) as i32).to_le_bytes());
                out.extend_from_slice(text.as_bytes());
                out.push(0);
            }
            b't' => {
                if !self.bytes[self.pos..].starts_with(b"true") {
                    return None;
                }
                self.pos += 4;
                out.push(BSON_DATA_BOOL);
                write_element_key(out, key);
                out.push(1);
            }
            b'f' => {
                if !self.bytes[self.pos..].starts_with(b"false") {
                    return None;
                }
                self.pos += 5;
                out.push(BSON_DATA_BOOL);
                write_element_key(out, key);
                out.push(0);
            }
            b'n' => {
                if !self.bytes[self.pos..].starts_with(b"null") {
                    return None;
                }
                self.pos += 4;
                out.push(BSON_DATA_NULL);
                write_element_key(out, key);
            }
            b'-' | b'0'..=b'9' => {
                let number = self.parse_number()?;
                write_number_element(out, key, number);
            }
            _ => return None,
        }
        Some(())
    }
}

/// Streaming JSON object -> BSON document. Returns `None` when the input needs
/// the reference DOM path.
pub(crate) fn try_json_to_bson(text: &str) -> Option<Vec<u8>> {
    let mut parser = JsonToBson {
        text,
        bytes: text.as_bytes(),
        pos: 0,
        seen_keys: Vec::new(),
    };
    parser.skip_ws();
    if parser.bytes.get(parser.pos) != Some(&b'{') {
        return None;
    }
    let mut out = Vec::with_capacity(text.len() + text.len() / 4 + 64);
    parser.parse_object(&mut out)?;
    parser.skip_ws();
    if parser.pos != parser.bytes.len() {
        return None;
    }
    Some(out)
}

// ---------------------------------------------------------------------------
// BSON -> JSON
// ---------------------------------------------------------------------------

fn read_i32_le(buffer: &[u8], index: usize) -> Option<i32> {
    let bytes: [u8; 4] = buffer.get(index..index + 4)?.try_into().ok()?;
    Some(i32::from_le_bytes(bytes))
}

fn find_nul(buffer: &[u8], start: usize, limit: usize) -> Option<usize> {
    if start >= limit {
        return None;
    }
    buffer[start..limit]
        .iter()
        .position(|&byte| byte == 0)
        .map(|offset| start + offset)
}

struct BsonToJson<'a> {
    buffer: &'a [u8],
    seen_keys: Vec<&'a str>,
}

impl<'a> BsonToJson<'a> {
    fn parse_document(
        &mut self,
        cursor: &mut usize,
        parent_end: usize,
        is_array: bool,
        out: &mut String,
    ) -> Option<()> {
        let buffer = self.buffer;
        let start = *cursor;
        let size = read_i32_le(buffer, start)?;
        if size < 5 {
            return None;
        }
        let end = start.checked_add(size as usize)?;
        if end > parent_end || end > buffer.len() {
            return None;
        }
        if buffer[end - 1] != 0 {
            return None;
        }
        let content_end = end - 1;
        let mut position = start + 4;
        let mark = self.seen_keys.len();
        out.push(if is_array { '[' } else { '{' });
        let mut count = 0usize;
        while position < content_end {
            let element_type = buffer[position];
            position += 1;
            let key_end = find_nul(buffer, position, content_end)?;
            let key_bytes = &buffer[position..key_end];
            position = key_end + 1;
            if is_array {
                if count > 0 {
                    out.push(',');
                }
            } else {
                let key = std::str::from_utf8(key_bytes).ok()?;
                if key.starts_with('$')
                    || array_index(key).is_some()
                    || self.seen_keys[mark..].contains(&key)
                {
                    return None;
                }
                self.seen_keys.push(key);
                if count > 0 {
                    out.push(',');
                }
                push_json_quote(out, key);
                out.push(':');
            }
            count += 1;
            self.parse_value(element_type, &mut position, content_end, out)?;
        }
        if position != content_end {
            return None;
        }
        if !is_array {
            self.seen_keys.truncate(mark);
        }
        out.push(if is_array { ']' } else { '}' });
        *cursor = end;
        Some(())
    }

    fn parse_value(
        &mut self,
        element_type: u8,
        position: &mut usize,
        limit: usize,
        out: &mut String,
    ) -> Option<()> {
        let buffer = self.buffer;
        match element_type {
            BSON_DATA_NUMBER => {
                let end = position.checked_add(8)?;
                if end > limit {
                    return None;
                }
                let bytes: [u8; 8] = buffer[*position..end].try_into().ok()?;
                *position = end;
                let number = f64::from_le_bytes(bytes);
                if number.is_finite() {
                    push_js_number(out, number);
                } else {
                    out.push_str("null");
                }
            }
            BSON_DATA_STRING => {
                let length_end = position.checked_add(4)?;
                if length_end > limit {
                    return None;
                }
                let length = read_i32_le(buffer, *position)?;
                if length <= 0 {
                    return None;
                }
                let string_end = length_end.checked_add(length as usize)?;
                if string_end > limit || buffer[string_end - 1] != 0 {
                    return None;
                }
                let text = std::str::from_utf8(&buffer[length_end..string_end - 1]).ok()?;
                push_json_quote(out, text);
                *position = string_end;
            }
            BSON_DATA_OBJECT => self.parse_document(position, limit, false, out)?,
            BSON_DATA_ARRAY => self.parse_document(position, limit, true, out)?,
            BSON_DATA_BOOL => {
                if *position >= limit {
                    return None;
                }
                let flag = buffer[*position];
                *position += 1;
                match flag {
                    0 => out.push_str("false"),
                    1 => out.push_str("true"),
                    _ => return None,
                }
            }
            BSON_DATA_NULL => out.push_str("null"),
            BSON_DATA_INT => {
                let end = position.checked_add(4)?;
                if end > limit {
                    return None;
                }
                let value = read_i32_le(buffer, *position)?;
                *position = end;
                push_js_number(out, value as f64);
            }
            _ => return None,
        }
        Some(())
    }
}

/// Streaming BSON document -> JSON. Returns `None` when the input needs the
/// reference DOM path.
pub(crate) fn try_bson_to_json(buffer: &[u8]) -> Option<String> {
    let mut parser = BsonToJson {
        buffer,
        seen_keys: Vec::new(),
    };
    let mut out = String::with_capacity(buffer.len());
    let mut cursor = 0usize;
    parser.parse_document(&mut cursor, buffer.len(), false, &mut out)?;
    if cursor != buffer.len() {
        return None;
    }
    Some(out)
}
