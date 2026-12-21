//! Port of `src/handlers/minecraftLang.ts`: converts JSON objects to Minecraft `.lang` files and back.

use crate::common::{change_ext, decode_cow};
use crate::errors::ConvertError;
use crate::format_handler::{FileData, FileFormat, FormatHandler, HandlerDefinition};
use crate::formats;
use crate::js_json::{array_index, js_ordered_entries, js_stringify_compact, json_quote};
use indexmap::IndexMap;
use serde_json::Value;
use std::collections::HashSet;

/// `String.prototype.trim()`: Rust's whitespace plus U+FEFF (which JS trims but Rust does not).
fn js_trim(text: &str) -> &str {
    text.trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}')
}

/// Fast path for JSON -> `.lang` when the input is a flat object whose keys are
/// non-array-index strings without duplicates and whose values are all strings.
/// Returns `None` for anything else so the DOM path reproduces JS semantics and errors.
fn try_flat_string_json_to_lang(text: &str) -> Option<Vec<u8>> {
    struct Parser<'a> {
        bytes: &'a [u8],
        pos: usize,
    }

    impl Parser<'_> {
        fn skip_ws(&mut self) {
            while matches!(self.bytes.get(self.pos), Some(b' ' | b'\t' | b'\n' | b'\r')) {
                self.pos += 1;
            }
        }

        fn hex4(&mut self) -> Option<u16> {
            let mut value = 0u16;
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

        fn parse_string(&mut self, out: &mut Vec<u8>) -> Option<()> {
            if self.bytes.get(self.pos) != Some(&b'"') {
                return None;
            }
            self.pos += 1;
            loop {
                let start = self.pos;
                while let Some(&byte) = self.bytes.get(self.pos) {
                    if byte == b'"' || byte == b'\\' || byte < 0x20 {
                        break;
                    }
                    self.pos += 1;
                }
                out.extend_from_slice(&self.bytes[start..self.pos]);
                match *self.bytes.get(self.pos)? {
                    b'"' => {
                        self.pos += 1;
                        return Some(());
                    }
                    b'\\' => {
                        self.pos += 1;
                        let escape = *self.bytes.get(self.pos)?;
                        self.pos += 1;
                        match escape {
                            b'"' => out.push(b'"'),
                            b'\\' => out.push(b'\\'),
                            b'/' => out.push(b'/'),
                            b'b' => out.push(0x08),
                            b'f' => out.push(0x0c),
                            b'n' => out.push(b'\n'),
                            b'r' => out.push(b'\r'),
                            b't' => out.push(b'\t'),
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
                                    0x10000
                                        + (((unit - 0xD800) as u32) << 10)
                                        + (low - 0xDC00) as u32
                                } else if (0xDC00..=0xDFFF).contains(&unit) {
                                    return None;
                                } else {
                                    unit as u32
                                };
                                let ch = char::from_u32(code)?;
                                let mut buffer = [0u8; 4];
                                out.extend_from_slice(ch.encode_utf8(&mut buffer).as_bytes());
                            }
                            _ => return None,
                        }
                    }
                    _ => return None,
                }
            }
        }
    }

    let mut parser = Parser {
        bytes: text.as_bytes(),
        pos: 0,
    };
    parser.skip_ws();
    if parser.bytes.get(parser.pos) != Some(&b'{') {
        return None;
    }
    parser.pos += 1;
    parser.skip_ws();
    let mut out = Vec::with_capacity(text.len());
    let mut seen: HashSet<String> = HashSet::new();
    if parser.bytes.get(parser.pos) == Some(&b'}') {
        parser.pos += 1;
        parser.skip_ws();
        return (parser.pos == parser.bytes.len()).then_some(out);
    }
    loop {
        parser.skip_ws();
        let mut key_bytes = Vec::new();
        parser.parse_string(&mut key_bytes)?;
        let key = String::from_utf8(key_bytes).ok()?;
        if array_index(&key).is_some() || seen.contains(&key) {
            return None;
        }
        parser.skip_ws();
        if parser.bytes.get(parser.pos) != Some(&b':') {
            return None;
        }
        parser.pos += 1;
        parser.skip_ws();
        if parser.bytes.get(parser.pos) != Some(&b'"') {
            return None;
        }
        if !seen.is_empty() {
            out.push(b'\n');
        }
        out.extend_from_slice(key.as_bytes());
        out.push(b'=');
        parser.parse_string(&mut out)?;
        seen.insert(key);
        parser.skip_ws();
        match *parser.bytes.get(parser.pos)? {
            b',' => parser.pos += 1,
            b'}' => {
                parser.pos += 1;
                break;
            }
            _ => return None,
        }
    }
    parser.skip_ws();
    (parser.pos == parser.bytes.len()).then_some(out)
}

/// `JSON.stringify(result, null, 2)` for a flat object of strings in JS property order.
fn js_stringify_pretty_two_spaces(entries: &[(&String, &String)]) -> String {
    if entries.is_empty() {
        return "{}".to_string();
    }
    let body: Vec<String> = entries
        .iter()
        .map(|(key, value)| format!("  {}: {}", json_quote(key), json_quote(value)))
        .collect();
    format!("{{\n{}\n}}", body.join(",\n"))
}

/// Port of `minecraftLangHandler`.
pub struct MinecraftLangHandler {
    definition: HandlerDefinition,
    ready: bool,
}

impl MinecraftLangHandler {
    /// Creates the handler in its uninitialized state.
    pub fn new() -> Self {
        let supported = vec![
            formats::json()
                .builder("json")
                .lossless()
                .from_to(true, true),
            formats::mc_lang()
                .builder("minecraft-lang")
                .lossless()
                .from_to(true, true),
        ];
        Self {
            definition: HandlerDefinition::with_formats("minecraftLang", supported),
            ready: false,
        }
    }
}

impl Default for MinecraftLangHandler {
    fn default() -> Self {
        Self::new()
    }
}

impl FormatHandler for MinecraftLangHandler {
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
        let mut output_files = Vec::with_capacity(input_files.len());
        for file in input_files {
            let text = decode_cow(&file.bytes);
            let text = text.as_ref();
            let result_bytes: Vec<u8>;

            if input_format.format == "json" && output_format.format == "minecraft-lang" {
                if let Some(fast) = try_flat_string_json_to_lang(text) {
                    result_bytes = fast;
                } else {
                    let value: Value = serde_json::from_str(text)
                        .map_err(|error| ConvertError::syntax_error(error.to_string()))?;
                    if value.is_null() {
                        return Err(ConvertError::type_error(
                            "Cannot convert undefined or null to object",
                        ));
                    }
                    let Value::Object(object) = value else {
                        return Err(ConvertError::type_error("JSON must be a flat object"));
                    };
                    let entries = js_ordered_entries(object.iter());
                    let mut result = Vec::new();
                    for (index, (key, value)) in entries.into_iter().enumerate() {
                        if index > 0 {
                            result.push(b'\n');
                        }
                        result.extend_from_slice(key.as_bytes());
                        result.push(b'=');
                        match value {
                            Value::String(text) => result.extend_from_slice(text.as_bytes()),
                            other => {
                                result.extend_from_slice(js_stringify_compact(other).as_bytes())
                            }
                        }
                    }
                    result_bytes = result;
                }
            } else if input_format.format == "minecraft-lang" && output_format.format == "json" {
                let mut result: IndexMap<String, String> = IndexMap::new();
                for raw_line in text.split('\n') {
                    let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
                    if js_trim(line).is_empty() || line.starts_with('#') {
                        continue;
                    }
                    let Some(index) = line.find('=') else {
                        continue;
                    };
                    let key = js_trim(&line[..index]).to_string();
                    let value = js_trim(&line[index + 1..]).to_string();
                    result.insert(key, value);
                }
                let ordered = js_ordered_entries(result.iter());
                result_bytes = js_stringify_pretty_two_spaces(&ordered).into_bytes();
            } else {
                return Err(ConvertError::type_error(format!(
                    "Unsupported conversion direction: {} -> {}",
                    input_format.internal, output_format.internal
                )));
            }

            output_files.push(FileData {
                name: change_ext(&file.name, &output_format.extension, ""),
                path: None,
                bytes: result_bytes,
            });
        }
        Ok(output_files)
    }
}
