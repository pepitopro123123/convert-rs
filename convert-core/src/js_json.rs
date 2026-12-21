//! JavaScript JSON helpers shared by handlers that mirror `JSON.stringify` / `JSON.parse`
//! object property behaviour.

use serde_json::Value;

const HEX_LOWER: &[u8; 16] = b"0123456789abcdef";

/// Appends `JSON.stringify(text)` to `out`.
pub(crate) fn push_json_quote(out: &mut String, text: &str) {
    out.push('"');
    let mut chunk_start = 0usize;
    for (index, ch) in text.char_indices() {
        let escape = match ch {
            '"' => Some("\\\""),
            '\\' => Some("\\\\"),
            '\u{08}' => Some("\\b"),
            '\u{0c}' => Some("\\f"),
            '\n' => Some("\\n"),
            '\r' => Some("\\r"),
            '\t' => Some("\\t"),
            c if (c as u32) < 0x20 => {
                out.push_str(&text[chunk_start..index]);
                out.push_str("\\u00");
                out.push(HEX_LOWER[((c as u32) >> 4) as usize & 0xF] as char);
                out.push(HEX_LOWER[(c as u32 & 0xF) as usize] as char);
                chunk_start = index + ch.len_utf8();
                continue;
            }
            _ => None,
        };
        if let Some(escape) = escape {
            out.push_str(&text[chunk_start..index]);
            out.push_str(escape);
            chunk_start = index + ch.len_utf8();
        }
    }
    out.push_str(&text[chunk_start..]);
    out.push('"');
}

/// JSON string literal as produced by `JSON.stringify(text)`.
pub(crate) fn json_quote(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    push_json_quote(&mut out, text);
    out
}

/// Whether `key` is a JS array-index property key (canonical numeric string in `0..=2^32-2`).
pub(crate) fn array_index(key: &str) -> Option<u64> {
    let bytes = key.as_bytes();
    if bytes.is_empty() || bytes.len() > 10 {
        return None;
    }
    if bytes[0] == b'0' {
        return (bytes.len() == 1).then_some(0);
    }
    if !bytes.iter().all(u8::is_ascii_digit) {
        return None;
    }
    let value: u64 = key.parse().ok()?;
    (value <= 4_294_967_294).then_some(value)
}

/// `Object.keys(obj)` order: array-index keys ascending, then insertion order.
pub(crate) fn js_ordered_entries<'a, V>(
    entries: impl Iterator<Item = (&'a String, &'a V)>,
) -> Vec<(&'a String, &'a V)> {
    let mut indices: Vec<(u64, &'a String, &'a V)> = Vec::new();
    let mut strings: Vec<(&'a String, &'a V)> = Vec::new();
    for (key, value) in entries {
        match array_index(key) {
            Some(index) => indices.push((index, key, value)),
            None => strings.push((key, value)),
        }
    }
    indices.sort_by_key(|(index, _, _)| *index);
    indices
        .into_iter()
        .map(|(_, key, value)| (key, value))
        .chain(strings)
        .collect()
}

struct StackBuffer {
    bytes: [u8; 48],
    len: usize,
}

impl std::fmt::Write for StackBuffer {
    fn write_str(&mut self, text: &str) -> std::fmt::Result {
        let end = self.len + text.len();
        if end > self.bytes.len() {
            return Err(std::fmt::Error);
        }
        self.bytes[self.len..end].copy_from_slice(text.as_bytes());
        self.len = end;
        Ok(())
    }
}

fn push_i64(out: &mut String, value: i64) {
    let mut buffer = [0u8; 20];
    let mut index = buffer.len();
    let mut magnitude = value.unsigned_abs();
    loop {
        index -= 1;
        buffer[index] = b'0' + (magnitude % 10) as u8;
        magnitude /= 10;
        if magnitude == 0 {
            break;
        }
    }
    if value < 0 {
        out.push('-');
    }
    out.push_str(std::str::from_utf8(&buffer[index..]).expect("ascii digits"));
}

/// Appends ECMAScript `Number::toString(10)` for an `f64` to `out`.
pub(crate) fn push_js_number(out: &mut String, value: f64) {
    if value == 0.0 {
        out.push('0');
        return;
    }
    if value.is_nan() {
        out.push_str("NaN");
        return;
    }
    if value.is_infinite() {
        out.push_str(if value > 0.0 { "Infinity" } else { "-Infinity" });
        return;
    }
    let negative = value < 0.0;
    let abs = value.abs();
    if negative {
        out.push('-');
    }
    // Exact safe integers print directly without going through scientific notation.
    if abs.fract() == 0.0 && abs < 9_007_199_254_740_992.0 {
        push_i64(out, abs as i64);
        return;
    }
    // Rust's LowerExp yields the shortest round-tripping decimal digits: "d.dddde±x" / "de±x".
    let mut scientific = StackBuffer {
        bytes: [0u8; 48],
        len: 0,
    };
    std::fmt::Write::write_fmt(&mut scientific, format_args!("{abs:e}"))
        .expect("48 bytes fit any f64 LowerExp form");
    let scientific = &scientific.bytes[..scientific.len];
    let e_pos = scientific
        .iter()
        .position(|&byte| byte == b'e')
        .expect("LowerExp contains exponent marker");
    let exponent_bytes = &scientific[e_pos + 1..];
    let mut exponent: i32 = 0;
    let mut negative_exponent = false;
    for (offset, &byte) in exponent_bytes.iter().enumerate() {
        match byte {
            b'-' if offset == 0 => negative_exponent = true,
            b'+' if offset == 0 => {}
            b'0'..=b'9' => exponent = exponent * 10 + (byte - b'0') as i32,
            _ => {}
        }
    }
    if negative_exponent {
        exponent = -exponent;
    }
    let mut digits_buffer = [0u8; 32];
    let mut digits_len = 0usize;
    for &byte in &scientific[..e_pos] {
        if byte != b'.' {
            digits_buffer[digits_len] = byte;
            digits_len += 1;
        }
    }
    while digits_len > 0 && digits_buffer[digits_len - 1] == b'0' {
        digits_len -= 1;
    }
    if digits_len == 0 {
        digits_buffer[0] = b'0';
        digits_len = 1;
    }
    let digits = std::str::from_utf8(&digits_buffer[..digits_len]).expect("ascii digits");
    let k = digits_len as i32;
    let n = exponent + 1;
    if k <= n && n <= 21 {
        out.push_str(digits);
        for _ in 0..(n - k) {
            out.push('0');
        }
    } else if 0 < n && n <= 21 {
        out.push_str(&digits[..n as usize]);
        out.push('.');
        out.push_str(&digits[n as usize..]);
    } else if -6 < n && n <= 0 {
        out.push_str("0.");
        for _ in 0..(-n) {
            out.push('0');
        }
        out.push_str(digits);
    } else if k == 1 {
        out.push_str(digits);
        out.push('e');
        out.push(if n - 1 >= 0 { '+' } else { '-' });
        push_i64(out, (n - 1).abs() as i64);
    } else {
        out.push_str(&digits[..1]);
        out.push('.');
        out.push_str(&digits[1..]);
        out.push('e');
        out.push(if n - 1 >= 0 { '+' } else { '-' });
        push_i64(out, (n - 1).abs() as i64);
    }
}

/// ECMAScript `Number::toString(10)` for an `f64` (used by `JSON.stringify` for numbers).
pub(crate) fn js_number_to_string(value: f64) -> String {
    let mut out = String::with_capacity(24);
    push_js_number(&mut out, value);
    out
}

/// `JSON.stringify(value)` compact form for a JSON value parsed by `JSON.parse`.
pub(crate) fn js_stringify_compact(value: &Value) -> String {
    match value {
        Value::Null => "null".to_string(),
        Value::Bool(true) => "true".to_string(),
        Value::Bool(false) => "false".to_string(),
        Value::Number(number) => js_number_to_string(number.as_f64().unwrap_or(f64::NAN)),
        Value::String(text) => json_quote(text),
        Value::Array(items) => {
            let parts: Vec<String> = items.iter().map(js_stringify_compact).collect();
            format!("[{}]", parts.join(","))
        }
        Value::Object(map) => {
            let parts: Vec<String> = js_ordered_entries(map.iter())
                .into_iter()
                .map(|(key, value)| format!("{}:{}", json_quote(key), js_stringify_compact(value)))
                .collect();
            format!("{{{}}}", parts.join(","))
        }
    }
}
