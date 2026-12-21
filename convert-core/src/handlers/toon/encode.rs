//! TOON encoder: port of the `encode` path of `@toon-format/toon` v4.4.0 with
//! its default options (comma delimiter, indent size 2, no replacer/raw strings).

use super::value::{FieldNode, Val};
use crate::js_json::push_js_number;
use indexmap::IndexMap;

struct Writer {
    out: String,
    first_line: bool,
}

impl Writer {
    fn new(capacity: usize) -> Self {
        Self {
            out: String::with_capacity(capacity),
            first_line: true,
        }
    }

    fn new_line(&mut self, depth: usize) {
        if self.first_line {
            self.first_line = false;
        } else {
            self.out.push('\n');
        }
        const SPACES: &str = "                                                                ";
        let mut remaining = depth * 2;
        while remaining > 0 {
            let count = remaining.min(SPACES.len());
            self.out.push_str(&SPACES[..count]);
            remaining -= count;
        }
    }
}

pub(super) fn encode_toon(value: &Val, capacity_hint: usize) -> String {
    let mut writer = Writer::new(capacity_hint);
    write_json_value(value, 0, &mut writer);
    writer.out
}

fn push_usize(out: &mut String, value: usize) {
    let mut buffer = [0u8; 20];
    let mut index = buffer.len();
    let mut magnitude = value;
    loop {
        index -= 1;
        buffer[index] = b'0' + (magnitude % 10) as u8;
        magnitude /= 10;
        if magnitude == 0 {
            break;
        }
    }
    out.push_str(std::str::from_utf8(&buffer[index..]).expect("ascii digits"));
}

fn is_boolean_or_null_literal(token: &str) -> bool {
    matches!(token, "true" | "false" | "null")
}

fn is_numeric_like(value: &str) -> bool {
    let bytes = value.as_bytes();
    let mut i = 0usize;
    if i < bytes.len() && (bytes[i] == b'+' || bytes[i] == b'-') {
        i += 1;
    }
    let digits_start = i;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
    }
    if i == digits_start {
        return false;
    }
    if i < bytes.len() && bytes[i] == b'.' {
        i += 1;
        let fraction_start = i;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
        if i == fraction_start {
            return false;
        }
    }
    if i < bytes.len() && (bytes[i] == b'e' || bytes[i] == b'E') {
        i += 1;
        if i < bytes.len() && (bytes[i] == b'+' || bytes[i] == b'-') {
            i += 1;
        }
        let exponent_start = i;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
        if i == exponent_start {
            return false;
        }
    }
    i == bytes.len()
}

fn is_valid_unquoted_key(key: &str) -> bool {
    let bytes = key.as_bytes();
    if bytes.is_empty() {
        return false;
    }
    if !(bytes[0].is_ascii_alphabetic() || bytes[0] == b'_') {
        return false;
    }
    bytes[1..]
        .iter()
        .all(|b| b.is_ascii_alphanumeric() || *b == b'_' || *b == b'.')
}

fn is_safe_unquoted(value: &str) -> bool {
    let bytes = value.as_bytes();
    let Some(&first) = bytes.first() else {
        return false;
    };
    let last = bytes[bytes.len() - 1];
    if matches!(first, b' ' | b'\t' | b'-' | b'#') || matches!(last, b' ' | b'\t') {
        return false;
    }
    if is_boolean_or_null_literal(value) {
        return false;
    }
    if matches!(first, b'+' | b'-' | b'0'..=b'9') && is_numeric_like(value) {
        return false;
    }
    for &byte in bytes {
        if matches!(
            byte,
            b':' | b'"' | b'\\' | b'[' | b']' | b'{' | b'}' | b',' | 0x00..=0x1F
        ) {
            return false;
        }
    }
    true
}

fn write_escaped(out: &mut String, value: &str) {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let bytes = value.as_bytes();
    let mut chunk_start = 0usize;
    for (index, &byte) in bytes.iter().enumerate() {
        match byte {
            b'\\' => {
                out.push_str(&value[chunk_start..index]);
                out.push_str("\\\\");
            }
            b'"' => {
                out.push_str(&value[chunk_start..index]);
                out.push_str("\\\"");
            }
            b'\n' => {
                out.push_str(&value[chunk_start..index]);
                out.push_str("\\n");
            }
            b'\r' => {
                out.push_str(&value[chunk_start..index]);
                out.push_str("\\r");
            }
            b'\t' => {
                out.push_str(&value[chunk_start..index]);
                out.push_str("\\t");
            }
            0x00..=0x1F => {
                out.push_str(&value[chunk_start..index]);
                out.push_str("\\u00");
                out.push(HEX[(byte >> 4) as usize] as char);
                out.push(HEX[(byte & 0xF) as usize] as char);
            }
            _ => continue,
        }
        chunk_start = index + 1;
    }
    out.push_str(&value[chunk_start..]);
}

fn write_string_literal(out: &mut String, value: &str) {
    if is_safe_unquoted(value) {
        out.push_str(value);
    } else {
        out.push('"');
        write_escaped(out, value);
        out.push('"');
    }
}

fn write_key(out: &mut String, key: &str) {
    if is_valid_unquoted_key(key) {
        out.push_str(key);
    } else {
        out.push('"');
        write_escaped(out, key);
        out.push('"');
    }
}

fn write_primitive(out: &mut String, value: &Val) {
    match value {
        Val::Null => out.push_str("null"),
        Val::Bool(true) => out.push_str("true"),
        Val::Bool(false) => out.push_str("false"),
        Val::Number(number) => push_js_number(out, *number),
        Val::String(text) => write_string_literal(out, text),
        _ => {}
    }
}

fn write_join_primitives(out: &mut String, values: &[Val]) {
    for (index, value) in values.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        write_primitive(out, value);
    }
}

fn write_field_segment(out: &mut String, fields: &[FieldNode]) {
    for (index, field) in fields.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        write_key(out, &field.name);
        if let Some(children) = &field.children {
            out.push('{');
            write_field_segment(out, children);
            out.push('}');
        }
    }
}

fn write_header(
    out: &mut String,
    length: usize,
    key: Option<&str>,
    fields: Option<&[FieldNode]>,
    keyed: bool,
) {
    if let Some(key) = key {
        write_key(out, key);
    }
    out.push('[');
    push_usize(out, length);
    if keyed {
        out.push(':');
    }
    out.push(']');
    if let Some(fields) = fields {
        out.push('{');
        write_field_segment(out, fields);
        out.push('}');
    }
    out.push(':');
}

fn is_encodable_primitive(value: &Val) -> bool {
    matches!(
        value,
        Val::Null | Val::Bool(_) | Val::Number(_) | Val::String(_)
    )
}

fn is_json_array(value: &Val) -> bool {
    matches!(value, Val::Array(_))
}

fn is_json_object(value: &Val) -> bool {
    matches!(value, Val::Object(_))
}

fn is_array_of_primitives(items: &[Val]) -> bool {
    items.is_empty() || items.iter().all(is_encodable_primitive)
}

fn is_array_of_arrays(items: &[Val]) -> bool {
    items.is_empty() || items.iter().all(is_json_array)
}

fn is_array_of_objects(items: &[Val]) -> bool {
    items.is_empty() || items.iter().all(is_json_object)
}

fn extract_tabular_fields(rows: &[&IndexMap<String, Val>]) -> Option<Vec<FieldNode>> {
    if rows.is_empty() {
        return None;
    }
    let first = rows[0];
    if first.is_empty() {
        return None;
    }
    let keys: Vec<&String> = first.keys().collect();
    let column_count = keys.len();
    let mut columns: Vec<Vec<&Val>> = Vec::with_capacity(column_count);
    for _ in 0..column_count {
        columns.push(Vec::with_capacity(rows.len()));
    }
    for row in rows {
        if row.len() != column_count {
            return None;
        }
        for (column, key) in keys.iter().enumerate() {
            columns[column].push(row.get(*key)?);
        }
    }
    let mut field_nodes = Vec::with_capacity(column_count);
    for (key, column) in keys.into_iter().zip(columns.iter()) {
        field_nodes.push(classify_column(key.clone(), column)?);
    }
    Some(field_nodes)
}

fn extract_tabular_fields_from_array(items: &[Val]) -> Option<Vec<FieldNode>> {
    if items.is_empty() {
        return None;
    }
    let mut rows: Vec<&IndexMap<String, Val>> = Vec::with_capacity(items.len());
    for item in items {
        match item {
            Val::Object(obj) => rows.push(obj),
            _ => return None,
        }
    }
    extract_tabular_fields(&rows)
}

fn extract_keyed_tabular_fields(obj: &IndexMap<String, Val>) -> Option<Vec<FieldNode>> {
    if obj.len() < 2 {
        return None;
    }
    let mut rows: Vec<&IndexMap<String, Val>> = Vec::with_capacity(obj.len());
    for (_, value) in obj {
        match value {
            Val::Object(entry) if !entry.is_empty() => rows.push(entry),
            _ => return None,
        }
    }
    extract_tabular_fields(&rows)
}

fn classify_column(name: String, values: &[&Val]) -> Option<FieldNode> {
    if values.iter().all(|value| is_encodable_primitive(value)) {
        return Some(FieldNode {
            name,
            children: None,
        });
    }
    let mut objects: Vec<&IndexMap<String, Val>> = Vec::with_capacity(values.len());
    for value in values {
        match value {
            Val::Object(obj) if !obj.is_empty() => objects.push(obj),
            _ => return None,
        }
    }
    let children = extract_tabular_fields(&objects)?;
    Some(FieldNode {
        name,
        children: Some(children),
    })
}

fn write_leaf_values(
    out: &mut String,
    row: &IndexMap<String, Val>,
    fields: &[FieldNode],
    first: &mut bool,
) {
    for field in fields {
        let value = row.get(&field.name).expect("tabular field present");
        if let Some(children) = &field.children {
            let nested = match value {
                Val::Object(obj) => obj,
                _ => panic!("tabular nested field is an object"),
            };
            write_leaf_values(out, nested, children, first);
        } else {
            if !*first {
                out.push(',');
            }
            *first = false;
            write_primitive(out, value);
        }
    }
}

fn write_row_leaves(out: &mut String, row: &IndexMap<String, Val>, fields: &[FieldNode]) {
    let mut first = true;
    write_leaf_values(out, row, fields, &mut first);
}

fn write_json_value(value: &Val, depth: usize, writer: &mut Writer) {
    if is_encodable_primitive(value) {
        writer.new_line(depth);
        if let Val::String(text) = value {
            if text.starts_with('\u{FEFF}') {
                writer.out.push('"');
                write_escaped(&mut writer.out, text);
                writer.out.push('"');
                return;
            }
        }
        write_primitive(&mut writer.out, value);
        return;
    }
    match value {
        Val::Array(items) => write_array(None, items, depth, writer),
        Val::Object(obj) => {
            if let Some(fields) = extract_keyed_tabular_fields(obj) {
                write_keyed_object(None, obj, &fields, depth, writer);
            } else {
                write_object_entries(obj.iter(), depth, writer);
            }
        }
        _ => {}
    }
}

fn write_object_entries<'a, I>(entries: I, depth: usize, writer: &mut Writer)
where
    I: Iterator<Item = (&'a String, &'a Val)>,
{
    for (key, value) in entries {
        write_key_value_pair(key, value, depth, writer);
    }
}

fn write_key_value_pair(key: &str, value: &Val, depth: usize, writer: &mut Writer) {
    if is_encodable_primitive(value) {
        writer.new_line(depth);
        write_key(&mut writer.out, key);
        writer.out.push_str(": ");
        write_primitive(&mut writer.out, value);
    } else if let Val::Array(items) = value {
        write_array(Some(key), items, depth, writer);
    } else if let Val::Object(obj) = value {
        if let Some(fields) = extract_keyed_tabular_fields(obj) {
            write_keyed_object(Some(key), obj, &fields, depth, writer);
            return;
        }
        writer.new_line(depth);
        write_key(&mut writer.out, key);
        writer.out.push(':');
        if !obj.is_empty() {
            write_object_entries(obj.iter(), depth + 1, writer);
        }
    }
}

fn write_keyed_object(
    key: Option<&str>,
    value: &IndexMap<String, Val>,
    fields: &[FieldNode],
    depth: usize,
    writer: &mut Writer,
) {
    writer.new_line(depth);
    write_header(&mut writer.out, value.len(), key, Some(fields), true);
    write_keyed_entry_rows(value.iter(), fields, depth + 1, writer);
}

fn write_keyed_entry_rows<'a, I>(
    entries: I,
    fields: &[FieldNode],
    depth: usize,
    writer: &mut Writer,
) where
    I: Iterator<Item = (&'a String, &'a Val)>,
{
    for (entry_key, entry_value) in entries {
        let obj = match entry_value {
            Val::Object(obj) => obj,
            _ => panic!("keyed tabular entry is an object"),
        };
        writer.new_line(depth);
        write_key(&mut writer.out, entry_key);
        writer.out.push_str(": ");
        write_row_leaves(&mut writer.out, obj, fields);
    }
}

fn write_array(key: Option<&str>, items: &[Val], depth: usize, writer: &mut Writer) {
    if items.is_empty() {
        writer.new_line(depth);
        if let Some(key) = key {
            write_key(&mut writer.out, key);
            writer.out.push_str(": []");
        } else {
            writer.out.push_str("[]");
        }
        return;
    }
    if is_array_of_primitives(items) {
        writer.new_line(depth);
        write_inline_array_line(&mut writer.out, items, key);
        return;
    }
    if is_array_of_arrays(items)
        && items.iter().all(|item| match item {
            Val::Array(arr) => is_array_of_primitives(arr),
            _ => false,
        })
    {
        write_array_of_arrays_as_list_items(key, items, depth, writer);
        return;
    }
    if is_array_of_objects(items) {
        if let Some(fields) = extract_tabular_fields_from_array(items) {
            write_array_of_objects_as_tabular(key, items, &fields, depth, writer);
        } else {
            write_mixed_array_as_list_items(key, items, depth, writer);
        }
        return;
    }
    write_mixed_array_as_list_items(key, items, depth, writer);
}

fn write_array_of_arrays_as_list_items(
    prefix: Option<&str>,
    values: &[Val],
    depth: usize,
    writer: &mut Writer,
) {
    writer.new_line(depth);
    write_header(&mut writer.out, values.len(), prefix, None, false);
    for value in values {
        if let Val::Array(arr) = value {
            if is_array_of_primitives(arr) {
                writer.new_line(depth + 1);
                writer.out.push_str("- ");
                write_inline_array_line(&mut writer.out, arr, None);
            }
        }
    }
}

fn write_inline_array_line(out: &mut String, values: &[Val], prefix: Option<&str>) {
    write_header(out, values.len(), prefix, None, false);
    if !values.is_empty() {
        out.push(' ');
        write_join_primitives(out, values);
    }
}

fn write_array_of_objects_as_tabular(
    prefix: Option<&str>,
    rows: &[Val],
    fields: &[FieldNode],
    depth: usize,
    writer: &mut Writer,
) {
    writer.new_line(depth);
    write_header(&mut writer.out, rows.len(), prefix, Some(fields), false);
    write_tabular_rows(rows, fields, depth + 1, writer);
}

fn write_tabular_rows(rows: &[Val], fields: &[FieldNode], depth: usize, writer: &mut Writer) {
    for row in rows {
        if let Val::Object(obj) = row {
            writer.new_line(depth);
            write_row_leaves(&mut writer.out, obj, fields);
        }
    }
}

fn write_mixed_array_as_list_items(
    prefix: Option<&str>,
    items: &[Val],
    depth: usize,
    writer: &mut Writer,
) {
    writer.new_line(depth);
    write_header(&mut writer.out, items.len(), prefix, None, false);
    for item in items {
        write_list_item_value(item, depth + 1, writer);
    }
}

fn write_object_as_list_item(obj: &IndexMap<String, Val>, depth: usize, writer: &mut Writer) {
    if obj.is_empty() {
        writer.new_line(depth);
        writer.out.push('-');
        return;
    }
    let (first_key, first_value) = obj.iter().next().expect("nonempty object");
    if let Val::Array(first_items) = first_value {
        if is_array_of_objects(first_items) {
            if let Some(fields) = extract_tabular_fields_from_array(first_items) {
                writer.new_line(depth);
                writer.out.push_str("- ");
                write_header(
                    &mut writer.out,
                    first_items.len(),
                    Some(first_key),
                    Some(&fields),
                    false,
                );
                write_tabular_rows(first_items, &fields, depth + 2, writer);
                if obj.len() > 1 {
                    write_object_entries(obj.iter().skip(1), depth + 1, writer);
                }
                return;
            }
        }
    }
    if let Val::Object(first_obj) = first_value {
        if let Some(keyed_fields) = extract_keyed_tabular_fields(first_obj) {
            writer.new_line(depth);
            writer.out.push_str("- ");
            write_header(
                &mut writer.out,
                first_obj.len(),
                Some(first_key),
                Some(&keyed_fields),
                true,
            );
            write_keyed_entry_rows(first_obj.iter(), &keyed_fields, depth + 2, writer);
            if obj.len() > 1 {
                write_object_entries(obj.iter().skip(1), depth + 1, writer);
            }
            return;
        }
    }

    if is_encodable_primitive(first_value) {
        writer.new_line(depth);
        writer.out.push_str("- ");
        write_key(&mut writer.out, first_key);
        writer.out.push_str(": ");
        write_primitive(&mut writer.out, first_value);
    } else if let Val::Array(first_items) = first_value {
        if first_items.is_empty() {
            writer.new_line(depth);
            writer.out.push_str("- ");
            write_key(&mut writer.out, first_key);
            writer.out.push_str(": []");
        } else if is_array_of_primitives(first_items) {
            writer.new_line(depth);
            writer.out.push_str("- ");
            write_key(&mut writer.out, first_key);
            write_inline_array_line(&mut writer.out, first_items, None);
        } else {
            writer.new_line(depth);
            writer.out.push_str("- ");
            write_key(&mut writer.out, first_key);
            write_header(&mut writer.out, first_items.len(), None, None, false);
            for item in first_items {
                write_list_item_value(item, depth + 2, writer);
            }
        }
    } else if let Val::Object(first_obj) = first_value {
        writer.new_line(depth);
        writer.out.push_str("- ");
        write_key(&mut writer.out, first_key);
        writer.out.push(':');
        if !first_obj.is_empty() {
            write_object_entries(first_obj.iter(), depth + 2, writer);
        }
    }
    if obj.len() > 1 {
        write_object_entries(obj.iter().skip(1), depth + 1, writer);
    }
}

fn write_list_item_value(value: &Val, depth: usize, writer: &mut Writer) {
    if is_encodable_primitive(value) {
        writer.new_line(depth);
        writer.out.push_str("- ");
        write_primitive(&mut writer.out, value);
    } else if let Val::Array(items) = value {
        if is_array_of_primitives(items) {
            writer.new_line(depth);
            writer.out.push_str("- ");
            write_inline_array_line(&mut writer.out, items, None);
        } else {
            writer.new_line(depth);
            writer.out.push_str("- ");
            write_header(&mut writer.out, items.len(), None, None, false);
            for item in items {
                write_list_item_value(item, depth + 1, writer);
            }
        }
    } else if let Val::Object(obj) = value {
        write_object_as_list_item(obj, depth, writer);
    }
}
