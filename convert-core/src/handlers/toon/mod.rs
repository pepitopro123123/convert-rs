//! Port of `src/handlers/toon.ts`: JSON <-> TOON conversion via the default
//! options of `@toon-format/toon` v4.4.0 (implemented in pure Rust).

mod decode;
mod decode_parse;
mod decode_scan;
mod encode;
mod json;
mod value;

use crate::common::{change_ext, decode_cow};
use crate::errors::ConvertError;
use crate::format_handler::{FileData, FileFormat, FormatHandler, HandlerDefinition};
use crate::formats;

use value::stringify_value;

/// `JSON.stringify(decodeToon(text))`.
fn decode_toon(text: &str) -> Result<String, ConvertError> {
    let decoded = decode::decode_toon(text)?;
    Ok(stringify_value(&decoded))
}

/// Port of `class toonHandler`.
pub struct ToonHandler {
    definition: HandlerDefinition,
    ready: bool,
}

impl ToonHandler {
    pub fn new() -> Self {
        let supported = vec![
            formats::json()
                .builder("json")
                .lossless()
                .from_to(true, true),
            formats::toon()
                .builder("toon")
                .lossless()
                .from_to(true, true),
        ];
        Self {
            definition: HandlerDefinition::with_formats("toon", supported),
            ready: false,
        }
    }
}

impl Default for ToonHandler {
    fn default() -> Self {
        Self::new()
    }
}

impl FormatHandler for ToonHandler {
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
        let toon_mime = formats::toon().mime;
        let mut output_files = Vec::with_capacity(input_files.len());

        if input_format.mime == json_mime {
            if output_format.mime != toon_mime {
                return Err(ConvertError::type_error(format!(
                    "Unsupported output format MIME: {}",
                    output_format.mime
                )));
            }
            for file in input_files {
                let text = decode_cow(&file.bytes);
                let normalized = json::parse_json_normalized(text.as_ref())?;
                let toon_data = encode::encode_toon(&normalized, text.len());
                output_files.push(FileData {
                    name: change_ext(&file.name, "toon", ""),
                    path: None,
                    bytes: toon_data.into_bytes(),
                });
            }
            Ok(output_files)
        } else if input_format.mime == toon_mime {
            if output_format.mime != json_mime {
                return Err(ConvertError::type_error(format!(
                    "Unsupported output format MIME: {}",
                    output_format.mime
                )));
            }
            for file in input_files {
                let toon_data = decode_cow(&file.bytes);
                let json_data = decode_toon(&toon_data)?;
                output_files.push(FileData {
                    name: change_ext(&file.name, "json", ""),
                    path: None,
                    bytes: json_data.into_bytes(),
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
