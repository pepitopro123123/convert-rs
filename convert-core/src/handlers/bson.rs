//! Port of `src/handlers/bson.ts`: converts JSON to BSON and BSON to JSON.
//!
//! The codec is a pure-Rust port of the `bson` npm package (v7.3.3) defaults used by
//! the original handler: `BSON.serialize(value)` (checkKeys=false, ignoreUndefined=true)
//! and `BSON.deserialize(bytes)` (promoteValues=true, promoteLongs=true, bsonRegExp=false).
//! `JSON.parse` is reproduced with a small dedicated parser so numbers become IEEE-754
//! doubles like in JavaScript and lone surrogate escapes become U+FFFD on UTF-8 encoding.

use super::bson_fast::{try_bson_to_json, try_json_to_bson};
use crate::common::{change_ext, decode, decode_cow};
use crate::errors::ConvertError;
use crate::format_handler::{FileData, FileFormat, FormatHandler, HandlerDefinition};
use crate::formats;
use crate::js_json::{js_number_to_string, js_ordered_entries, json_quote};
use indexmap::IndexMap;

const ARRAY_ROOT_KEY: &str = "$convertArrayRoot";

// ---------------------------------------------------------------------------
// JS-like value model
// ---------------------------------------------------------------------------

/// A JavaScript value as produced by `JSON.parse` or by `BSON.deserialize` with
/// the defaults the handler uses. Object properties keep insertion order (the
/// JS integer-key reordering is applied when enumerating or stringifying).
#[derive(Debug, Clone)]
enum JsVal {
    Null,
    Undefined,
    Bool(bool),
    Number(f64),
    String(String),
    Array(Vec<JsVal>),
    Object(IndexMap<String, JsVal>),
    ObjectId([u8; 12]),
    /// JS `Date` time value in milliseconds (`NaN` for an invalid date).
    Date(f64),
    /// Native JS `RegExp` (`bsonRegExp: false`); `JSON.stringify` renders `{}`.
    RegExp,
    /// `Binary`; subtype 4 with 16 bytes was converted to a `UUID` during deserialization.
    Binary {
        bytes: Vec<u8>,
        uuid: bool,
    },
    /// `Code`; `scope` is the object of a `CodeWScope` value, or `None` for plain code.
    Code {
        code: String,
        scope: Option<Box<JsVal>>,
    },
    /// `DBRef`; `fields` holds the remaining properties after `$ref`, `$id`, `$db`.
    DbRef {
        collection: String,
        oid: Box<JsVal>,
        db: Option<String>,
        fields: IndexMap<String, JsVal>,
    },
    Decimal128([u8; 16]),
    Long {
        low: i32,
        high: i32,
    },
    Timestamp {
        i: u32,
        t: u32,
    },
    MaxKey,
    MinKey,
}

// ---------------------------------------------------------------------------
// JSON.parse
// ---------------------------------------------------------------------------

struct JsonParser<'a> {
    text: &'a str,
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> JsonParser<'a> {
    fn new(text: &'a str) -> Self {
        Self {
            text,
            bytes: text.as_bytes(),
            pos: 0,
        }
    }

    fn unexpected(&self) -> ConvertError {
        ConvertError::syntax_error("Unexpected token in JSON")
    }

    fn skip_ws(&mut self) {
        while let Some(&b) = self.bytes.get(self.pos) {
            if matches!(b, b' ' | b'\t' | b'\n' | b'\r') {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn parse_value(&mut self) -> Result<JsVal, ConvertError> {
        self.skip_ws();
        let Some(&b) = self.bytes.get(self.pos) else {
            return Err(ConvertError::syntax_error("Unexpected end of JSON input"));
        };
        match b {
            b'{' => self.parse_object(),
            b'[' => self.parse_array(),
            b'"' => self.parse_string().map(JsVal::String),
            b't' => self.expect_literal("true", JsVal::Bool(true)),
            b'f' => self.expect_literal("false", JsVal::Bool(false)),
            b'n' => self.expect_literal("null", JsVal::Null),
            b'-' | b'0'..=b'9' => self.parse_number(),
            _ => Err(self.unexpected()),
        }
    }

    fn expect_literal(&mut self, literal: &str, value: JsVal) -> Result<JsVal, ConvertError> {
        if self.text[self.pos..].starts_with(literal) {
            self.pos += literal.len();
            Ok(value)
        } else {
            Err(self.unexpected())
        }
    }

    fn read_hex4(&mut self) -> Result<u16, ConvertError> {
        let mut value: u16 = 0;
        for _ in 0..4 {
            let Some(&b) = self.bytes.get(self.pos) else {
                return Err(ConvertError::syntax_error("Unexpected end of JSON input"));
            };
            let digit = match b {
                b'0'..=b'9' => b - b'0',
                b'a'..=b'f' => b - b'a' + 10,
                b'A'..=b'F' => b - b'A' + 10,
                _ => return Err(self.unexpected()),
            };
            value = (value << 4) | digit as u16;
            self.pos += 1;
        }
        Ok(value)
    }

    fn parse_string(&mut self) -> Result<String, ConvertError> {
        self.pos += 1; // opening quote
        let mut out = String::new();
        loop {
            let Some(ch) = self.text[self.pos..].chars().next() else {
                return Err(ConvertError::syntax_error("Unterminated string in JSON"));
            };
            self.pos += ch.len_utf8();
            match ch {
                '"' => return Ok(out),
                '\\' => {
                    let Some(esc) = self.text[self.pos..].chars().next() else {
                        return Err(ConvertError::syntax_error("Unterminated string in JSON"));
                    };
                    self.pos += esc.len_utf8();
                    match esc {
                        '"' => out.push('"'),
                        '\\' => out.push('\\'),
                        '/' => out.push('/'),
                        'b' => out.push('\u{08}'),
                        'f' => out.push('\u{0c}'),
                        'n' => out.push('\n'),
                        'r' => out.push('\r'),
                        't' => out.push('\t'),
                        'u' => {
                            let code = self.read_hex4()?;
                            if (0xD800..=0xDBFF).contains(&code) {
                                let saved = self.pos;
                                if self.text[self.pos..].starts_with("\\u") {
                                    self.pos += 2;
                                    match self.read_hex4() {
                                        Ok(low) if (0xDC00..=0xDFFF).contains(&low) => {
                                            let scalar = 0x10000
                                                + (((code as u32) - 0xD800) << 10)
                                                + ((low as u32) - 0xDC00);
                                            if let Some(c) = char::from_u32(scalar) {
                                                out.push(c);
                                            }
                                        }
                                        Ok(_) => {
                                            // The high surrogate is lone: JS replaces it with
                                            // U+FFFD when the string is encoded as UTF-8.
                                            self.pos = saved;
                                            out.push('\u{FFFD}');
                                        }
                                        Err(error) => return Err(error),
                                    }
                                } else {
                                    out.push('\u{FFFD}');
                                }
                            } else if (0xDC00..=0xDFFF).contains(&code) {
                                out.push('\u{FFFD}');
                            } else if let Some(c) = char::from_u32(code as u32) {
                                out.push(c);
                            }
                        }
                        _ => return Err(self.unexpected()),
                    }
                }
                c if (c as u32) < 0x20 => return Err(self.unexpected()),
                c => out.push(c),
            }
        }
    }

    fn parse_number(&mut self) -> Result<JsVal, ConvertError> {
        let start = self.pos;
        let len = self.bytes.len();
        if self.bytes.get(self.pos) == Some(&b'-') {
            self.pos += 1;
        }
        match self.bytes.get(self.pos) {
            Some(b'0') => {
                self.pos += 1;
                if matches!(self.bytes.get(self.pos), Some(b'0'..=b'9')) {
                    return Err(self.unexpected());
                }
            }
            Some(b'1'..=b'9') => {
                self.pos += 1;
                while matches!(self.bytes.get(self.pos), Some(b'0'..=b'9')) {
                    self.pos += 1;
                }
            }
            _ => return Err(self.unexpected()),
        }
        if self.bytes.get(self.pos) == Some(&b'.') {
            self.pos += 1;
            if !matches!(self.bytes.get(self.pos), Some(b'0'..=b'9')) {
                return Err(self.unexpected());
            }
            while matches!(self.bytes.get(self.pos), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        if matches!(self.bytes.get(self.pos), Some(b'e') | Some(b'E')) {
            self.pos += 1;
            if matches!(self.bytes.get(self.pos), Some(b'+') | Some(b'-')) {
                self.pos += 1;
            }
            if !matches!(self.bytes.get(self.pos), Some(b'0'..=b'9')) {
                return Err(self.unexpected());
            }
            while matches!(self.bytes.get(self.pos), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        let slice = &self.text[start..self.pos.min(len)];
        match slice.parse::<f64>() {
            Ok(number) => Ok(JsVal::Number(number)),
            Err(_) => Err(self.unexpected()),
        }
    }

    fn parse_object(&mut self) -> Result<JsVal, ConvertError> {
        self.pos += 1; // {
        let mut map: IndexMap<String, JsVal> = IndexMap::new();
        self.skip_ws();
        if self.bytes.get(self.pos) == Some(&b'}') {
            self.pos += 1;
            return Ok(JsVal::Object(map));
        }
        loop {
            self.skip_ws();
            if self.bytes.get(self.pos) != Some(&b'"') {
                return Err(self.unexpected());
            }
            let key = self.parse_string()?;
            self.skip_ws();
            if self.bytes.get(self.pos) != Some(&b':') {
                return Err(self.unexpected());
            }
            self.pos += 1;
            let value = self.parse_value()?;
            map.insert(key, value);
            self.skip_ws();
            match self.bytes.get(self.pos) {
                Some(b',') => {
                    self.pos += 1;
                }
                Some(b'}') => {
                    self.pos += 1;
                    return Ok(JsVal::Object(map));
                }
                _ => return Err(self.unexpected()),
            }
        }
    }

    fn parse_array(&mut self) -> Result<JsVal, ConvertError> {
        self.pos += 1; // [
        let mut items = Vec::new();
        self.skip_ws();
        if self.bytes.get(self.pos) == Some(&b']') {
            self.pos += 1;
            return Ok(JsVal::Array(items));
        }
        loop {
            let value = self.parse_value()?;
            items.push(value);
            self.skip_ws();
            match self.bytes.get(self.pos) {
                Some(b',') => {
                    self.pos += 1;
                }
                Some(b']') => {
                    self.pos += 1;
                    return Ok(JsVal::Array(items));
                }
                _ => return Err(self.unexpected()),
            }
        }
    }
}

fn parse_json(text: &str) -> Result<JsVal, ConvertError> {
    let mut parser = JsonParser::new(text);
    let value = parser.parse_value()?;
    parser.skip_ws();
    if parser.pos != parser.bytes.len() {
        return Err(parser.unexpected());
    }
    Ok(value)
}

// ---------------------------------------------------------------------------
// BSON.serialize (JSON values only)
// ---------------------------------------------------------------------------

const BSON_DATA_NUMBER: u8 = 1;
const BSON_DATA_STRING: u8 = 2;
const BSON_DATA_OBJECT: u8 = 3;
const BSON_DATA_ARRAY: u8 = 4;
const BSON_DATA_NULL: u8 = 10;
const BSON_DATA_INT: u8 = 16;

fn serialize_bson(root: &JsVal) -> Result<Vec<u8>, ConvertError> {
    match root {
        JsVal::Null => Ok(vec![0x05, 0x00, 0x00, 0x00, 0x00]),
        JsVal::Object(map) => serialize_document_object(map),
        _ => Err(ConvertError::bson(
            "serialize does not support non-object as the root input",
        )),
    }
}

fn wrap_document(body: Vec<u8>) -> Vec<u8> {
    let total = (4 + body.len() + 1) as i32;
    let mut out = Vec::with_capacity(total as usize);
    out.extend_from_slice(&total.to_le_bytes());
    out.extend_from_slice(&body);
    out.push(0x00);
    out
}

fn write_cstring(out: &mut Vec<u8>, key: &str) {
    out.extend_from_slice(key.as_bytes());
    out.push(0x00);
}

fn write_string_payload(out: &mut Vec<u8>, text: &str) {
    let size = (text.len() + 1) as i32;
    out.extend_from_slice(&size.to_le_bytes());
    out.extend_from_slice(text.as_bytes());
    out.push(0x00);
}

fn serialize_document_object(map: &IndexMap<String, JsVal>) -> Result<Vec<u8>, ConvertError> {
    let mut body = Vec::new();
    for (key, value) in js_ordered_entries(map.iter()) {
        let ignored = matches!(key.as_str(), "$db" | "$ref" | "$id" | "$clusterTime");
        if !ignored && key.contains('\0') {
            return Err(ConvertError::bson(format!(
                "key {key} must not contain null bytes"
            )));
        }
        serialize_element(key, value, &mut body)?;
    }
    Ok(wrap_document(body))
}

fn serialize_document_array(items: &[JsVal]) -> Result<Vec<u8>, ConvertError> {
    let mut body = Vec::new();
    for (index, value) in items.iter().enumerate() {
        serialize_element(&index.to_string(), value, &mut body)?;
    }
    Ok(wrap_document(body))
}

fn serialize_element(key: &str, value: &JsVal, out: &mut Vec<u8>) -> Result<(), ConvertError> {
    match value {
        JsVal::Null => {
            out.push(BSON_DATA_NULL);
            write_cstring(out, key);
        }
        JsVal::Bool(flag) => {
            out.push(0x08);
            write_cstring(out, key);
            out.push(if *flag { 1 } else { 0 });
        }
        JsVal::Number(number) => {
            let is_negative_zero = *number == 0.0 && number.is_sign_negative();
            let is_safe_integer = number.is_finite()
                && number.fract() == 0.0
                && number.abs() <= 9_007_199_254_740_991.0;
            if !is_negative_zero
                && is_safe_integer
                && *number <= 2_147_483_647.0
                && *number >= -2_147_483_648.0
            {
                out.push(BSON_DATA_INT);
                write_cstring(out, key);
                out.extend_from_slice(&(*number as i32).to_le_bytes());
            } else {
                out.push(BSON_DATA_NUMBER);
                write_cstring(out, key);
                out.extend_from_slice(&number.to_le_bytes());
            }
        }
        JsVal::String(text) => {
            out.push(BSON_DATA_STRING);
            write_cstring(out, key);
            write_string_payload(out, text);
        }
        JsVal::Array(items) => {
            out.push(BSON_DATA_ARRAY);
            write_cstring(out, key);
            let nested = serialize_document_array(items)?;
            out.extend_from_slice(&nested);
        }
        JsVal::Object(map) => {
            out.push(BSON_DATA_OBJECT);
            write_cstring(out, key);
            let nested = serialize_document_object(map)?;
            out.extend_from_slice(&nested);
        }
        // `JSON.parse` only produces the variants handled above.
        _ => {
            return Err(ConvertError::bson(
                "serialize does not support non-object as the root input",
            ));
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// BSON.deserialize
// ---------------------------------------------------------------------------

fn get_i32(buf: &[u8], index: usize) -> i32 {
    let mut value: u32 = 0;
    for offset in 0..4 {
        let byte = buf.get(index + offset).copied().unwrap_or(0) as u32;
        value |= byte << (8 * offset);
    }
    value as i32
}

fn get_u32_complete(buf: &[u8], index: usize) -> u32 {
    u32::from_le_bytes([buf[index], buf[index + 1], buf[index + 2], buf[index + 3]])
}

fn find_nul(buf: &[u8], start: usize) -> Option<usize> {
    if start >= buf.len() {
        return None;
    }
    buf[start..]
        .iter()
        .position(|&b| b == 0)
        .map(|relative| start + relative)
}

fn to_potential_dbref(value: JsVal) -> JsVal {
    let JsVal::Object(map) = &value else {
        return value;
    };
    let has_id = matches!(
        map.get("$id"),
        Some(other) if !matches!(other, JsVal::Null | JsVal::Undefined)
    );
    let reference = match map.get("$ref") {
        Some(JsVal::String(text)) => text,
        _ => return value,
    };
    let db_ok = match map.get("$db") {
        None => true,
        Some(JsVal::String(_)) => true,
        _ => false,
    };
    if !has_id || !db_ok {
        return value;
    }
    let oid = match map.get("$id") {
        Some(other) => other.clone(),
        None => return value,
    };
    let supplied_db = match map.get("$db") {
        Some(JsVal::String(text)) => Some(text.clone()),
        _ => None,
    };
    let mut fields: IndexMap<String, JsVal> = IndexMap::new();
    for (key, field_value) in js_ordered_entries(map.iter()) {
        if key != "$ref" && key != "$id" && key != "$db" {
            fields.insert(key.clone(), field_value.clone());
        }
    }
    let mut collection = reference.clone();
    let mut db = supplied_db;
    let parts: Vec<&str> = reference.split('.').collect();
    if parts.len() == 2 {
        db = Some(parts[0].to_string());
        collection = parts[1].to_string();
    }
    JsVal::DbRef {
        collection,
        oid: Box::new(oid),
        db,
        fields,
    }
}

#[derive(Clone)]
enum PropName {
    Key(String),
    Index(u32),
}

impl PropName {
    fn display(&self) -> String {
        match self {
            Self::Key(key) => key.clone(),
            Self::Index(index) => index.to_string(),
        }
    }
}

struct Frame {
    holding: JsVal,
    element_type: u8,
    property_name: PropName,
    function_string: Option<String>,
    last_index: usize,
    is_array: bool,
    array_index: u32,
    /// `null` (None), `true` or `false` like `isPossibleDBRef` in the JS frames.
    is_possible_dbref: Option<bool>,
}

fn assign_value(dest: &mut JsVal, name: PropName, value: JsVal) {
    match dest {
        JsVal::Object(map) => {
            if let PropName::Key(key) = name {
                map.insert(key, value);
            }
        }
        JsVal::Array(items) => items.push(value),
        _ => {}
    }
}

fn parse_bson_string(buf: &[u8], index: &mut usize, fatal: bool) -> Result<String, ConvertError> {
    let len = buf.len();
    let string_size = get_i32(buf, *index);
    let start = *index + 4;
    let fits = string_size > 0
        && (string_size as usize) <= len.saturating_sub(start)
        && buf.get(start + string_size as usize - 1).copied() == Some(0);
    if !fits {
        return Err(ConvertError::bson("bad string length in bson"));
    }
    let bytes = &buf[start..start + string_size as usize - 1];
    let decoded = if fatal {
        std::str::from_utf8(bytes)
            .map_err(|_| ConvertError::bson("Invalid UTF-8 string in BSON document"))?
            .to_string()
    } else {
        String::from_utf8_lossy(bytes).into_owned()
    };
    *index = start + string_size as usize;
    Ok(decoded)
}

fn deserialize_bson(buffer: &[u8]) -> Result<JsVal, ConvertError> {
    let len = buffer.len();
    let size = get_i32(buffer, 0);
    if size < 5 {
        return Err(ConvertError::bson(format!(
            "bson size must be >= 5, is {size}"
        )));
    }
    if len != size as usize {
        return Err(ConvertError::bson(format!(
            "buffer length {len} must === bson size {size}"
        )));
    }
    if buffer.get(size as usize - 1).copied() != Some(0) {
        return Err(ConvertError::bson(
            "One object, sized correctly, with a spot for an EOO, but the EOO isn't 0x00",
        ));
    }
    deserialize_object(buffer)
}

fn deserialize_object(buf: &[u8]) -> Result<JsVal, ConvertError> {
    let len = buf.len();
    let start_index = 0usize;
    if len < 5 {
        return Err(ConvertError::bson("corrupt bson message < 5 bytes long"));
    }
    let size = get_i32(buf, 0);
    if size < 5 || (size as usize) > len {
        return Err(ConvertError::bson("corrupt bson message"));
    }

    let mut root = JsVal::Object(IndexMap::new());
    let mut stack: Vec<Frame> = Vec::new();
    let mut root_is_possible_dbref: Option<bool> = None;
    let mut root_array_index: u32 = 0;
    let mut current_is_array = false;
    let mut index: usize = 4;

    loop {
        if index >= len {
            return Err(ConvertError::bson("Bad BSON Document: illegal CString"));
        }
        let element_type = buf[index];
        index += 1;

        if element_type == 0 {
            if let Some(frame) = stack.last() {
                if index != frame.last_index {
                    return Err(ConvertError::bson(if frame.is_array {
                        "corrupted array bson"
                    } else {
                        "Bad BSON Document: object not properly terminated"
                    }));
                }
                let completed = stack.pop().unwrap();
                current_is_array = stack.last().map(|frame| frame.is_array).unwrap_or(false);
                let result = match completed.element_type {
                    BSON_DATA_OBJECT => {
                        if completed.is_possible_dbref == Some(true) {
                            to_potential_dbref(completed.holding)
                        } else {
                            completed.holding
                        }
                    }
                    BSON_DATA_ARRAY => completed.holding,
                    0x0f => JsVal::Code {
                        code: completed.function_string.unwrap_or_default(),
                        scope: Some(Box::new(completed.holding)),
                    },
                    _ => unreachable!(),
                };
                let dest = match stack.last_mut() {
                    Some(frame) => &mut frame.holding,
                    None => &mut root,
                };
                assign_value(dest, completed.property_name, result);
                continue;
            }
            break;
        }

        let key_start = index;
        let Some(key_end) = find_nul(buf, key_start) else {
            return Err(ConvertError::bson("Bad BSON Document: illegal CString"));
        };
        let name = if current_is_array {
            if let Some(frame) = stack.last_mut() {
                let value = frame.array_index;
                frame.array_index = frame.array_index.wrapping_add(1);
                PropName::Index(value)
            } else {
                let value = root_array_index;
                root_array_index = root_array_index.wrapping_add(1);
                PropName::Index(value)
            }
        } else {
            PropName::Key(String::from_utf8_lossy(&buf[key_start..key_end]).into_owned())
        };

        if let Some(frame) = stack.last_mut() {
            if frame.is_possible_dbref != Some(false) {
                if let PropName::Key(key) = &name {
                    if key.starts_with('$') {
                        frame.is_possible_dbref =
                            Some(matches!(key.as_str(), "$ref" | "$id" | "$db"));
                    }
                }
            }
        } else if root_is_possible_dbref != Some(false) {
            if let PropName::Key(key) = &name {
                if key.starts_with('$') {
                    root_is_possible_dbref = Some(matches!(key.as_str(), "$ref" | "$id" | "$db"));
                }
            }
        }

        index = key_end + 1;
        let mut value: Option<JsVal> = None;
        let mut is_deferred = false;

        match element_type {
            BSON_DATA_NUMBER => {
                let mut bytes = [0u8; 8];
                for (offset, slot) in bytes.iter_mut().enumerate() {
                    *slot = buf.get(index + offset).copied().unwrap_or(0);
                }
                index += 8;
                value = Some(JsVal::Number(f64::from_le_bytes(bytes)));
            }
            BSON_DATA_STRING => {
                let text = parse_bson_string(buf, &mut index, true)?;
                value = Some(JsVal::String(text));
            }
            BSON_DATA_OBJECT => {
                let object_size = get_i32(buf, index);
                if object_size < 5 || (object_size as usize) > len.saturating_sub(index) {
                    return Err(ConvertError::bson("bad embedded document length in bson"));
                }
                let last_index = index + object_size as usize;
                stack.push(Frame {
                    holding: JsVal::Object(IndexMap::new()),
                    element_type: BSON_DATA_OBJECT,
                    property_name: name.clone(),
                    function_string: None,
                    last_index,
                    is_array: false,
                    array_index: 0,
                    is_possible_dbref: None,
                });
                current_is_array = false;
                index += 4;
                is_deferred = true;
            }
            BSON_DATA_ARRAY => {
                let object_size = get_i32(buf, index);
                if object_size < 5 || (object_size as usize) > len.saturating_sub(index) {
                    return Err(ConvertError::bson("bad embedded array length in bson"));
                }
                let last_index = index + object_size as usize;
                stack.push(Frame {
                    holding: JsVal::Array(Vec::new()),
                    element_type: BSON_DATA_ARRAY,
                    property_name: name.clone(),
                    function_string: None,
                    last_index,
                    is_array: true,
                    array_index: 0,
                    is_possible_dbref: Some(false),
                });
                current_is_array = true;
                index += 4;
                is_deferred = true;
            }
            0x05 => {
                let mut binary_size = get_i32(buf, index);
                index += 4;
                let total_binary_size = binary_size;
                let sub_type = buf.get(index).copied().unwrap_or(0);
                index += 1;
                if binary_size < 0 {
                    return Err(ConvertError::bson(
                        "Negative binary type element size found",
                    ));
                }
                if binary_size as usize > len {
                    return Err(ConvertError::bson(
                        "Binary type size larger than document size",
                    ));
                }
                if sub_type == 2 {
                    binary_size = get_i32(buf, index);
                    index += 4;
                    if binary_size < 0 {
                        return Err(ConvertError::bson(
                            "Negative binary type element size found for subtype 0x02",
                        ));
                    }
                    let difference = total_binary_size as i64 - 4;
                    if binary_size as i64 > difference {
                        return Err(ConvertError::bson(
                            "Binary type with subtype 0x02 contains too long binary size",
                        ));
                    }
                    if (binary_size as i64) < difference {
                        return Err(ConvertError::bson(
                            "Binary type with subtype 0x02 contains too short binary size",
                        ));
                    }
                }
                let start = index.min(len);
                let end = index.saturating_add(binary_size as usize).min(len);
                let bytes = buf[start..end].to_vec();
                let uuid = sub_type == 4 && bytes.len() == 16;
                index = index.saturating_add(binary_size as usize);
                value = Some(JsVal::Binary { bytes, uuid });
            }
            0x06 => {
                value = Some(JsVal::Undefined);
            }
            0x07 => {
                let mut bytes = [0u8; 12];
                for (offset, slot) in bytes.iter_mut().enumerate() {
                    *slot = buf.get(index + offset).copied().unwrap_or(0);
                }
                index += 12;
                value = Some(JsVal::ObjectId(bytes));
            }
            0x08 => {
                let flag = match buf.get(index).copied() {
                    Some(0) => false,
                    Some(1) => true,
                    _ => return Err(ConvertError::bson("illegal boolean type value")),
                };
                index += 1;
                value = Some(JsVal::Bool(flag));
            }
            0x09 => {
                let low = get_i32(buf, index);
                let high = get_i32(buf, index + 4);
                index += 8;
                let ms = high as f64 * 4_294_967_296.0 + (low as u32) as f64;
                let time = if ms.is_finite() && ms.abs() <= 8_640_000_000_000_000.0 {
                    ms
                } else {
                    f64::NAN
                };
                value = Some(JsVal::Date(time));
            }
            BSON_DATA_NULL => {
                value = Some(JsVal::Null);
            }
            0x0b => {
                let Some(pattern_end) = find_nul(buf, index) else {
                    return Err(ConvertError::bson("Bad BSON Document: illegal CString"));
                };
                let _source = String::from_utf8_lossy(&buf[index..pattern_end]).into_owned();
                index = pattern_end + 1;
                let Some(options_end) = find_nul(buf, index) else {
                    return Err(ConvertError::bson("Bad BSON Document: illegal CString"));
                };
                let _options = String::from_utf8_lossy(&buf[index..options_end]).into_owned();
                index = options_end + 1;
                // `new RegExp(source, flags)` with valid pattern/options serializes as `{}`.
                value = Some(JsVal::RegExp);
            }
            0x0c => {
                let namespace = parse_bson_string(buf, &mut index, true)?;
                let mut oid = [0u8; 12];
                for (offset, slot) in oid.iter_mut().enumerate() {
                    *slot = buf.get(index + offset).copied().unwrap_or(0);
                }
                index += 12;
                let parts: Vec<&str> = namespace.split('.').collect();
                let (collection, db) = if parts.len() == 2 {
                    (parts[1].to_string(), Some(parts[0].to_string()))
                } else {
                    (namespace, None)
                };
                value = Some(JsVal::DbRef {
                    collection,
                    oid: Box::new(JsVal::ObjectId(oid)),
                    db,
                    fields: IndexMap::new(),
                });
            }
            0x0d => {
                let code = parse_bson_string(buf, &mut index, true)?;
                value = Some(JsVal::Code { code, scope: None });
            }
            0x0e => {
                let symbol = parse_bson_string(buf, &mut index, true)?;
                value = Some(JsVal::String(symbol));
            }
            0x0f => {
                let total_size = get_i32(buf, index);
                index += 4;
                if total_size < 13 {
                    return Err(ConvertError::bson(
                        "code_w_scope total size shorter minimum expected length",
                    ));
                }
                let string_size = get_i32(buf, index);
                index += 4;
                let remaining = len.saturating_sub(index);
                if string_size <= 0
                    || (string_size as usize) > remaining
                    || buf.get(index + string_size as usize - 1).copied() != Some(0)
                {
                    return Err(ConvertError::bson("bad string length in bson"));
                }
                let function_string =
                    std::str::from_utf8(&buf[index..index + string_size as usize - 1])
                        .map_err(|_| ConvertError::bson("Invalid UTF-8 string in BSON document"))?
                        .to_string();
                index += string_size as usize;
                let scope_index = index;
                let object_size = get_i32(buf, index);
                if object_size < 5 || (object_size as usize) > len.saturating_sub(index) {
                    return Err(ConvertError::bson(
                        "bad scope document size in code_w_scope",
                    ));
                }
                let expected = 8i64 + object_size as i64 + string_size as i64;
                if (total_size as i64) < expected {
                    return Err(ConvertError::bson(
                        "code_w_scope total size is too short, truncating scope",
                    ));
                }
                if (total_size as i64) > expected {
                    return Err(ConvertError::bson(
                        "code_w_scope total size is too long, clips outer document",
                    ));
                }
                stack.push(Frame {
                    holding: JsVal::Object(IndexMap::new()),
                    element_type: 0x0f,
                    property_name: name.clone(),
                    function_string: Some(function_string),
                    last_index: scope_index + object_size as usize,
                    is_array: false,
                    array_index: 0,
                    is_possible_dbref: None,
                });
                current_is_array = false;
                index = scope_index + 4;
                is_deferred = true;
            }
            BSON_DATA_INT => {
                value = Some(JsVal::Number(get_i32(buf, index) as f64));
                index += 4;
            }
            0x11 => {
                if len.saturating_sub(index) < 8 {
                    return Err(ConvertError::bson(
                        "Timestamp constructed from { t, i } must provide a positive t",
                    ));
                }
                let i = get_u32_complete(buf, index);
                let t = get_u32_complete(buf, index + 4);
                index += 8;
                value = Some(JsVal::Timestamp { i, t });
            }
            0x12 => {
                let low = get_i32(buf, index);
                let high = get_i32(buf, index + 4);
                index += 8;
                let combined = ((high as i64) << 32) | (low as u32 as i64);
                if (-9_007_199_254_740_992..=9_007_199_254_740_992).contains(&combined) {
                    value = Some(JsVal::Number(combined as f64));
                } else {
                    value = Some(JsVal::Long { low, high });
                }
            }
            0x13 => {
                let mut bytes = [0u8; 16];
                for (offset, slot) in bytes.iter_mut().enumerate() {
                    *slot = buf.get(index + offset).copied().unwrap_or(0);
                }
                index += 16;
                value = Some(JsVal::Decimal128(bytes));
            }
            0x7f => {
                value = Some(JsVal::MaxKey);
            }
            0xff => {
                value = Some(JsVal::MinKey);
            }
            _ => {
                return Err(ConvertError::bson(format!(
                    "Detected unknown BSON type {:x} for fieldname \"{}\"",
                    element_type,
                    name.display()
                )));
            }
        }

        if !is_deferred {
            let dest = match stack.last_mut() {
                Some(frame) => &mut frame.holding,
                None => &mut root,
            };
            assign_value(dest, name, value.unwrap());
        }
    }

    if !stack.is_empty() {
        return Err(ConvertError::bson(
            "corrupted bson, more objects expected based on the current document size",
        ));
    }
    if size as usize != index - start_index {
        return Err(ConvertError::bson("corrupt object bson"));
    }
    if root_is_possible_dbref == Some(true) {
        Ok(to_potential_dbref(root))
    } else {
        Ok(root)
    }
}

// ---------------------------------------------------------------------------
// JSON.stringify
// ---------------------------------------------------------------------------

fn hex_lower(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &byte in bytes {
        out.push(DIGITS[(byte >> 4) as usize] as char);
        out.push(DIGITS[(byte & 0x0f) as usize] as char);
    }
    out
}

fn base64_encode(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity((bytes.len() + 2) / 3 * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = chunk.get(1).copied().unwrap_or(0) as u32;
        let b2 = chunk.get(2).copied().unwrap_or(0) as u32;
        let combined = (b0 << 16) | (b1 << 8) | b2;
        out.push(ALPHABET[((combined >> 18) & 0x3f) as usize] as char);
        out.push(ALPHABET[((combined >> 12) & 0x3f) as usize] as char);
        if chunk.len() > 1 {
            out.push(ALPHABET[((combined >> 6) & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(ALPHABET[(combined & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

fn uuid_string(bytes: &[u8]) -> String {
    format!(
        "{}-{}-{}-{}-{}",
        hex_lower(&bytes[0..4]),
        hex_lower(&bytes[4..6]),
        hex_lower(&bytes[6..8]),
        hex_lower(&bytes[8..10]),
        hex_lower(&bytes[10..16])
    )
}

fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = (if mp < 10 { mp + 3 } else { mp - 9 }) as u32;
    (if month <= 2 { year + 1 } else { year }, month, day)
}

fn format_iso_date(ms: i64) -> String {
    let days = ms.div_euclid(86_400_000);
    let time = ms.rem_euclid(86_400_000);
    let (year, month, day) = civil_from_days(days);
    let year_text = if year < 0 {
        format!("-{:06}", -year)
    } else if year > 9999 {
        format!("+{:06}", year)
    } else {
        format!("{year:04}")
    };
    let hour = time / 3_600_000;
    let minute = (time % 3_600_000) / 60_000;
    let second = (time % 60_000) / 1000;
    let millis = time % 1000;
    format!("{year_text}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.{millis:03}Z")
}

fn decimal128_to_string(bytes: &[u8; 16]) -> String {
    let low = i32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
    let midl = i32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
    let midh = i32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]);
    let high = i32::from_le_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]);
    let mut out = String::new();
    if high < 0 {
        out.push('-');
    }
    let combination = (high >> 26) & 0x1f;
    let significand_msb;
    let biased_exponent;
    if (combination >> 3) == 3 {
        if combination == 30 {
            out.push_str("Infinity");
            return out;
        }
        if combination == 31 {
            return "NaN".to_string();
        }
        biased_exponent = (high >> 15) & 0x3fff;
        significand_msb = 0x08 + ((high >> 14) & 0x01);
    } else {
        significand_msb = (high >> 14) & 0x07;
        biased_exponent = (high >> 17) & 0x3fff;
    }
    let exponent = biased_exponent - 6176;
    let mut parts: [u32; 4] = [
        ((high & 0x3fff) + ((significand_msb & 0x0f) << 14)) as u32,
        midh as u32,
        midl as u32,
        low as u32,
    ];
    let mut significand = [0u8; 36];
    let is_zero = parts.iter().all(|&part| part == 0);
    if !is_zero {
        for k in (0..4).rev() {
            let mut remainder: u64 = 0;
            for part in parts.iter_mut() {
                let current = (remainder << 32) | (*part as u64);
                *part = (current / 1_000_000_000) as u32;
                remainder = current % 1_000_000_000;
            }
            let mut least_digits = remainder as u32;
            if least_digits == 0 {
                continue;
            }
            for j in (0..9).rev() {
                significand[k * 9 + j] = (least_digits % 10) as u8;
                least_digits /= 10;
            }
        }
    }
    let mut index: usize = 0;
    let mut significand_digits: i32;
    if is_zero {
        significand_digits = 1;
        significand[0] = 0;
    } else {
        significand_digits = 36;
        while significand[index] == 0 {
            significand_digits -= 1;
            index += 1;
        }
    }
    let scientific_exponent = significand_digits - 1 + exponent;
    if scientific_exponent >= 34 || scientific_exponent <= -7 || exponent > 0 {
        if significand_digits > 34 {
            out.push('0');
            if exponent > 0 {
                out.push_str(&format!("E+{exponent}"));
            } else if exponent < 0 {
                out.push_str(&format!("E{exponent}"));
            }
            return out;
        }
        out.push((b'0' + significand[index]) as char);
        index += 1;
        significand_digits -= 1;
        if significand_digits != 0 {
            out.push('.');
        }
        for _ in 0..significand_digits {
            out.push((b'0' + significand[index]) as char);
            index += 1;
        }
        out.push('E');
        if scientific_exponent > 0 {
            out.push_str(&format!("+{scientific_exponent}"));
        } else {
            out.push_str(&scientific_exponent.to_string());
        }
    } else if exponent >= 0 {
        for _ in 0..significand_digits {
            out.push((b'0' + significand[index]) as char);
            index += 1;
        }
    } else {
        let mut radix_position = significand_digits + exponent;
        if radix_position > 0 {
            for _ in 0..radix_position {
                out.push((b'0' + significand[index]) as char);
                index += 1;
            }
        } else {
            out.push('0');
        }
        out.push('.');
        loop {
            let previous = radix_position;
            radix_position += 1;
            if previous < 0 {
                out.push('0');
            } else {
                break;
            }
        }
        let count = significand_digits - (radix_position - 1).max(0);
        for _ in 0..count {
            out.push((b'0' + significand[index]) as char);
            index += 1;
        }
    }
    out
}

fn stringify_object(map: &IndexMap<String, JsVal>) -> String {
    let mut parts = Vec::new();
    for (key, value) in js_ordered_entries(map.iter()) {
        if matches!(value, JsVal::Undefined) {
            continue;
        }
        parts.push(format!("{}:{}", json_quote(key), stringify_value(value)));
    }
    format!("{{{}}}", parts.join(","))
}

fn stringify_value(value: &JsVal) -> String {
    match value {
        JsVal::Null | JsVal::Undefined => "null".to_string(),
        JsVal::Bool(true) => "true".to_string(),
        JsVal::Bool(false) => "false".to_string(),
        JsVal::Number(number) => {
            if number.is_finite() {
                js_number_to_string(*number)
            } else {
                "null".to_string()
            }
        }
        JsVal::String(text) => json_quote(text),
        JsVal::Array(items) => {
            let parts: Vec<String> = items.iter().map(stringify_value).collect();
            format!("[{}]", parts.join(","))
        }
        JsVal::Object(map) => stringify_object(map),
        JsVal::ObjectId(bytes) => json_quote(&hex_lower(bytes)),
        JsVal::Date(time) => {
            if time.is_nan() {
                "null".to_string()
            } else {
                json_quote(&format_iso_date(*time as i64))
            }
        }
        JsVal::RegExp | JsVal::MaxKey | JsVal::MinKey => "{}".to_string(),
        JsVal::Binary { bytes, uuid } => {
            if *uuid {
                json_quote(&uuid_string(bytes))
            } else {
                json_quote(&base64_encode(bytes))
            }
        }
        JsVal::Code { code, scope } => match scope {
            None => format!("{{\"code\":{}}}", json_quote(code)),
            Some(scope) => format!(
                "{{\"code\":{},\"scope\":{}}}",
                json_quote(code),
                stringify_value(scope)
            ),
        },
        JsVal::DbRef {
            collection,
            oid,
            db,
            fields,
        } => {
            let mut object: IndexMap<String, JsVal> = IndexMap::new();
            object.insert("$ref".to_string(), JsVal::String(collection.clone()));
            object.insert("$id".to_string(), (**oid).clone());
            for (key, field_value) in fields {
                object.insert(key.clone(), field_value.clone());
            }
            if let Some(db) = db {
                object.insert("$db".to_string(), JsVal::String(db.clone()));
            }
            stringify_object(&object)
        }
        JsVal::Decimal128(bytes) => format!(
            "{{\"$numberDecimal\":{}}}",
            json_quote(&decimal128_to_string(bytes))
        ),
        JsVal::Long { low, high } => {
            format!("{{\"high\":{},\"low\":{},\"unsigned\":false}}", high, low)
        }
        JsVal::Timestamp { i, t } => {
            let combined = ((*t as u64) << 32) | (*i as u64);
            format!("{{\"$timestamp\":\"{combined}\"}}")
        }
    }
}

fn json_from_bson(value: &JsVal) -> String {
    if let JsVal::Object(map) = value {
        let entries = js_ordered_entries(map.iter());
        if entries.len() == 1
            && entries[0].0 == ARRAY_ROOT_KEY
            && matches!(entries[0].1, JsVal::Array(_))
        {
            return stringify_value(entries[0].1);
        }
    }
    stringify_value(value)
}

// ---------------------------------------------------------------------------
// Handler
// ---------------------------------------------------------------------------

/// Port of `bsonHandler`.
pub struct BsonHandler {
    definition: HandlerDefinition,
    ready: bool,
}

impl BsonHandler {
    /// Creates the handler in its uninitialized state.
    pub fn new() -> Self {
        let supported = vec![
            formats::json()
                .builder("json")
                .lossless()
                .from_to(true, true),
            formats::bson()
                .builder("bson")
                .lossless()
                .from_to(true, true),
        ];
        Self {
            definition: HandlerDefinition::with_formats("bson", supported),
            ready: false,
        }
    }
}

impl Default for BsonHandler {
    fn default() -> Self {
        Self::new()
    }
}

impl FormatHandler for BsonHandler {
    fn definition(&self) -> &HandlerDefinition {
        &self.definition
    }

    fn is_ready(&self) -> bool {
        self.ready
    }

    fn init(&mut self) -> Result<(), ConvertError> {
        self.ready = true;
        Ok(())
    }

    fn do_convert(
        &mut self,
        input_files: &[FileData],
        input_format: &FileFormat,
        output_format: &FileFormat,
    ) -> Result<Vec<FileData>, ConvertError> {
        let json_mime = formats::json().mime;
        let bson_mime = formats::bson().mime;
        let mut output_files = Vec::with_capacity(input_files.len());

        if input_format.mime == json_mime {
            if output_format.mime != bson_mime {
                return Err(ConvertError::type_error(format!(
                    "Unsupported output format: {}",
                    output_format.internal
                )));
            }
            for file in input_files {
                let bytes = if let Some(bytes) = try_json_to_bson(decode_cow(&file.bytes).as_ref())
                {
                    bytes
                } else {
                    let text = decode(&file.bytes);
                    let mut json_data = parse_json(&text)?;
                    if matches!(json_data, JsVal::Array(_)) {
                        let mut wrapper: IndexMap<String, JsVal> = IndexMap::new();
                        wrapper.insert(ARRAY_ROOT_KEY.to_string(), json_data);
                        json_data = JsVal::Object(wrapper);
                    }
                    serialize_bson(&json_data)?
                };
                output_files.push(FileData {
                    name: change_ext(&file.name, "bson", ""),
                    path: None,
                    bytes,
                });
            }
            Ok(output_files)
        } else if input_format.mime == bson_mime {
            if output_format.mime != json_mime {
                return Err(ConvertError::type_error(format!(
                    "Unsupported output format: {}",
                    output_format.internal
                )));
            }
            for file in input_files {
                let text = if let Some(text) = try_bson_to_json(&file.bytes) {
                    text
                } else {
                    let bson_data = deserialize_bson(&file.bytes)?;
                    json_from_bson(&bson_data)
                };
                output_files.push(FileData {
                    name: change_ext(&file.name, "json", ""),
                    path: None,
                    bytes: text.into_bytes(),
                });
            }
            Ok(output_files)
        } else {
            Err(ConvertError::type_error(format!(
                "Unsupported input format: {}",
                input_format.internal
            )))
        }
    }
}
