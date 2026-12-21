//! Port of `src/handlers/htmlEmbed.ts`: embeds files into a single HTML document.

use crate::base64::{append_base64, base64_encoded_len};
use crate::common::{change_ext, decode};
use crate::errors::ConvertError;
use crate::format_handler::{FileData, FileFormat, FormatHandler, HandlerDefinition};
use crate::formats;

/// Appends HTML-escaped text, matching `text.replace('&').replace('<').replace('>')`.
fn append_escaped_text(out: &mut Vec<u8>, text: &str) {
    let bytes = text.as_bytes();
    let mut start = 0;
    for (index, &byte) in bytes.iter().enumerate() {
        let replacement: &[u8] = match byte {
            b'&' => b"&amp;",
            b'<' => b"&lt;",
            b'>' => b"&gt;",
            _ => continue,
        };
        out.extend_from_slice(&bytes[start..index]);
        out.extend_from_slice(replacement);
        start = index + 1;
    }
    out.extend_from_slice(&bytes[start..]);
}

/// Port of `htmlEmbedHandler`.
pub struct HtmlEmbedHandler {
    definition: HandlerDefinition,
    ready: bool,
}

impl HtmlEmbedHandler {
    /// Creates the handler in its uninitialized state.
    pub fn new() -> Self {
        let supported = vec![
            formats::html().builder("html").lossless().to(),
            formats::png().builder("png").from(),
            formats::jpeg().builder("jpeg").from(),
            formats::webp().builder("webp").from(),
            formats::gif().builder("gif").from(),
            formats::svg().builder("svg").from(),
            formats::text().builder("text").from(),
            formats::mp4().builder("mp4").from(),
            formats::mp3().builder("mp3").from(),
        ];
        Self {
            definition: HandlerDefinition::with_formats("htmlEmbed", supported),
            ready: false,
        }
    }
}

impl Default for HtmlEmbedHandler {
    fn default() -> Self {
        Self::new()
    }
}

impl FormatHandler for HtmlEmbedHandler {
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
        if output_format.internal != "html" {
            return Err(ConvertError::type_error(format!(
                "Unsupported output format: {}",
                output_format.internal
            )));
        }

        let encoded_capacity: usize = input_files
            .iter()
            .map(|file| {
                if input_format.internal == "text" || input_format.internal == "svg" {
                    file.bytes.len() + 64
                } else {
                    base64_encoded_len(file.bytes.len()) + input_format.mime.len() * 2 + 128
                }
            })
            .sum();
        let mut html = Vec::with_capacity(22 + encoded_capacity);
        html.extend_from_slice(b"<meta charset=\"utf-8\">");
        for input_file in input_files {
            if input_format.internal == "text" {
                let text = decode(&input_file.bytes);
                html.extend_from_slice(b"<pre>");
                append_escaped_text(&mut html, &text);
                html.extend_from_slice(b"</pre>");
            } else if input_format.internal == "svg" {
                html.extend_from_slice(b"<div><template shadowrootmode=\"open\">");
                html.extend_from_slice(decode(&input_file.bytes).as_bytes());
                html.extend_from_slice(b"</template></div><br>");
            } else {
                let mime = &input_format.mime;
                if mime.starts_with("image/") {
                    html.extend_from_slice(b"<img src=\"data:");
                    html.extend_from_slice(mime.as_bytes());
                    html.extend_from_slice(b";base64,");
                    append_base64(&input_file.bytes, &mut html);
                    html.extend_from_slice(b"\"><br>");
                } else if mime.starts_with("audio/") {
                    html.extend_from_slice(b"<audio controls>\n            <source src=\"data:");
                    html.extend_from_slice(mime.as_bytes());
                    html.extend_from_slice(b";base64,");
                    append_base64(&input_file.bytes, &mut html);
                    html.extend_from_slice(b"\" type=\"");
                    html.extend_from_slice(mime.as_bytes());
                    html.extend_from_slice(b"\"></source>\n          </audio><br>");
                } else {
                    html.extend_from_slice(b"<video controls>\n            <source src=\"data:");
                    html.extend_from_slice(mime.as_bytes());
                    html.extend_from_slice(b";base64,");
                    append_base64(&input_file.bytes, &mut html);
                    html.extend_from_slice(b"\" type=\"");
                    html.extend_from_slice(mime.as_bytes());
                    html.extend_from_slice(b"\"></source>\n          </video><br>");
                }
            }
        }

        let first = input_files.first().ok_or_else(|| {
            ConvertError::type_error("Cannot read properties of undefined (reading 'name')")
        })?;
        Ok(vec![FileData {
            name: change_ext(&first.name, &output_format.extension, ""),
            path: None,
            bytes: html,
        }])
    }
}
