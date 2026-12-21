//! Port of `src/common/index.ts`: extension, text and small value helpers.

use serde_json::Value;
use std::borrow::Cow;

pub mod path;

/// `ownedBytes(bytes)`: a copy backed by its own buffer (a `Vec<u8>` always owns its data).
pub fn owned_bytes(bytes: &[u8]) -> Vec<u8> {
    bytes.to_vec()
}

/// `isStringRecord(value)`: a non-null, non-array object whose values are all strings.
/// An empty object satisfies the check, like `[].every(...)` in JS.
pub fn is_string_record(value: &Value) -> bool {
    match value {
        Value::Object(map) => map.values().all(Value::is_string),
        _ => false,
    }
}

/// `stripExt(name)`: removes the last extension, unless the only dot is at index 0.
pub fn strip_ext(name: &str) -> &str {
    match name.rfind('.') {
        Some(idx) if idx > 0 => &name[..idx],
        _ => name,
    }
}

/// `getExt(name)`: the text after the last dot, unless the only dot is at index 0.
pub fn get_ext(name: &str) -> &str {
    match name.rfind('.') {
        Some(idx) if idx > 0 => &name[idx + 1..],
        _ => "",
    }
}

/// `changeExt(name, newExt, suffix = "")`.
pub fn change_ext(name: &str, new_ext: &str, suffix: &str) -> String {
    format!("{}{}.{}", strip_ext(name), suffix, new_ext)
}

/// `decode(bytes)` without forcing an owned copy of valid UTF-8 input.
pub(crate) fn decode_cow(bytes: &[u8]) -> Cow<'_, str> {
    let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    String::from_utf8_lossy(bytes)
}

/// `decode(bytes)`: `new TextDecoder().decode(bytes)`.
///
/// UTF-8 with replacement on invalid sequences; a single leading UTF-8 BOM is stripped,
/// as `TextDecoder` does with its default `ignoreBOM: false`.
pub fn decode(bytes: &[u8]) -> String {
    decode_cow(bytes).into_owned()
}

/// `encode(text)`: `new TextEncoder().encode(text)` (UTF-8, no BOM).
pub fn encode(text: &str) -> Vec<u8> {
    text.as_bytes().to_vec()
}
