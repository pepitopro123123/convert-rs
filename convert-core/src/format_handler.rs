//! Port of `src/FormatHandler.ts`: format templates, builders, file data and path nodes.

use crate::errors::ConvertError;
use crate::formats::{FormatCategory, FormatDefinition};
use crate::settings::{ConvertOptions, FormatOptions};
use serde::{Deserialize, Serialize};

/// Unique identifier of a format across handlers, e.g. `image/png(png)`.
pub fn format_identifier(format: &(impl FormatInfo + ?Sized)) -> String {
    format!("{}({})", format.mime(), format.format())
}

/// Whether both formats describe the same format, regardless of which handler they come from.
///
/// JS `sameFormat(a, b)` is `a?.mime === b?.mime && a?.format === b?.format`, so two absent
/// formats compare equal.
pub fn same_format<A: FormatInfo + ?Sized, B: FormatInfo + ?Sized>(
    a: Option<&A>,
    b: Option<&B>,
) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => a.mime() == b.mime() && a.format() == b.format(),
        (None, None) => true,
        _ => false,
    }
}

/// The fields shared by [`FormatDefinition`] and [`FileFormat`], letting helpers accept both.
pub trait FormatInfo {
    fn mime(&self) -> &str;
    fn format(&self) -> &str;
}

impl FormatInfo for FormatDefinition {
    fn mime(&self) -> &str {
        &self.mime
    }
    fn format(&self) -> &str {
        &self.format
    }
}

impl FormatInfo for FileFormat {
    fn mime(&self) -> &str {
        &self.mime
    }
    fn format(&self) -> &str {
        &self.format
    }
}

/// `FileFormat`: a format from one handler's perspective.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileFormat {
    pub name: String,
    pub format: String,
    pub extension: String,
    pub mime: String,
    pub category: FormatCategory,
    /// Format identifier for the handler's internal reference.
    pub internal: String,
    /// Whether conversion **from** this format is supported.
    #[serde(default)]
    pub from: bool,
    /// Whether conversion **to** this format is supported.
    #[serde(default)]
    pub to: bool,
    /// Whether converting to this format should be preferred (mostly lossless). Defaults to `false`.
    #[serde(default)]
    pub lossless: bool,
    /// Conversion options honoured when converting **to** this format.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub options: Option<FormatOptions>,
}

impl FileFormat {
    /// The basic definition fields of this format.
    pub fn to_definition(&self) -> FormatDefinition {
        FormatDefinition {
            name: self.name.clone(),
            format: self.format.clone(),
            extension: self.extension.clone(),
            mime: self.mime.clone(),
            category: self.category.clone(),
        }
    }
}

impl FormatDefinition {
    /// Returns a builder to fluently create a [`FileFormat`] based on this definition.
    /// `internal` is the format identifier for the handler's internal reference.
    pub fn builder(&self, internal: &str) -> FormatBuilder {
        FormatBuilder::new(self, internal)
    }
}

/// Fluent builder for [`FileFormat`].
///
/// Finish the chain with [`FormatBuilder::from`], [`FormatBuilder::to`],
/// [`FormatBuilder::from_to`] or [`FormatBuilder::nowhere`]. `lossless` defaults to `false`.
#[derive(Debug, Clone)]
pub struct FormatBuilder {
    format: FileFormat,
}

impl FormatBuilder {
    /// `new FormatBuilder(definition, internal)`
    pub fn new(definition: &FormatDefinition, internal: &str) -> Self {
        Self {
            format: FileFormat {
                name: definition.name.clone(),
                format: definition.format.clone(),
                extension: definition.extension.clone(),
                mime: definition.mime.clone(),
                category: definition.category.clone(),
                internal: internal.to_string(),
                from: false,
                to: false,
                lossless: false,
                options: None,
            },
        }
    }

    /// Marks the format as lossless in this context (`lossless(value = true)`).
    pub fn lossless(mut self) -> Self {
        self.format.lossless = true;
        self
    }

    /// `lossless(value)` with an explicit value.
    pub fn lossless_value(mut self, value: bool) -> Self {
        self.format.lossless = value;
        self
    }

    /// Declares the conversion options honoured when converting **to** this format.
    pub fn options(mut self, value: FormatOptions) -> Self {
        self.format.options = Some(value);
        self
    }

    /// Builds a format that only allows conversion **from** it (`from(value = true)`).
    pub fn from(self) -> FileFormat {
        self.from_to(true, false)
    }

    /// `from(value)` with an explicit value.
    pub fn from_value(self, value: bool) -> FileFormat {
        self.from_to(value, false)
    }

    /// Builds a format that only allows conversion **to** it (`to(value = true)`).
    pub fn to(self) -> FileFormat {
        self.from_to(false, true)
    }

    /// `to(value)` with an explicit value.
    pub fn to_value(self, value: bool) -> FileFormat {
        self.from_to(false, value)
    }

    /// Builds a format that allows conversion **from** and **to** it (`fromTo(from = true, to = true)`).
    pub fn from_to(mut self, from: bool, to: bool) -> FileFormat {
        self.format.from = from;
        self.format.to = to;
        self.format
    }

    /// Builds a format that does not allow conversion.
    pub fn nowhere(self) -> FileFormat {
        self.from_to(false, false)
    }
}

/// `FileData`: a file name, optional virtual folder and bytes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileData {
    /// File name with extension.
    pub name: String,
    /// Folder the file sits in in an imaginary folder: relative, `/`-separated, no leading or
    /// trailing slashes. Missing for loose files.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// File contents.
    pub bytes: Vec<u8>,
}

/// `HandlerName` from `src/handlers/index.ts`.
pub type HandlerName = String;

/// `HandlerDefinition`: a handler's name, supported formats and optional metadata.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HandlerDefinition {
    /// Name of the tool being wrapped (e.g. "FFmpeg").
    pub name: HandlerName,
    /// List of supported input/output [`FileFormat`]s.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub supported_formats: Option<Vec<FileFormat>>,
    /// Whether the handler supports running in a Web Worker.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offload: Option<bool>,
    /// Whether the handler supports graceful aborting.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub abortable: Option<bool>,
    /// How good this handler's output is compared to others; defaults to `1`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quality: Option<f64>,
}

impl HandlerDefinition {
    /// A handler definition with just a name.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            supported_formats: None,
            offload: None,
            abortable: None,
            quality: None,
        }
    }

    /// A handler definition with a name and supported formats.
    pub fn with_formats(name: impl Into<String>, formats: Vec<FileFormat>) -> Self {
        Self {
            supported_formats: Some(formats),
            ..Self::new(name)
        }
    }
}

/// `ConvertPathNode`: one step of a conversion path (handler + format, optional options).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConvertPathNode {
    pub handler: HandlerDefinition,
    pub format: FileFormat,
    /// Options for the step that produces this node.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub options: Option<ConvertOptions>,
}

impl ConvertPathNode {
    /// `new ConvertPathNode(handler, format)` without options.
    pub fn new(handler: HandlerDefinition, format: FileFormat) -> Self {
        Self {
            handler,
            format,
            options: None,
        }
    }

    /// `new ConvertPathNode(handler, format, options)`.
    pub fn with_options(
        handler: HandlerDefinition,
        format: FileFormat,
        options: ConvertOptions,
    ) -> Self {
        Self {
            handler,
            format,
            options: Some(options),
        }
    }
}

/// `FormatHandler`: the common interface for converting between file formats.
///
/// The TS interface is async and receives a `ConvertContext` (browser UI glue); this sync core
/// trait keeps the handler contract (`ready`, `init`, `doConvert`) for the Rust handlers.
pub trait FormatHandler {
    /// The handler's public definition (name, supported formats, metadata).
    fn definition(&self) -> &HandlerDefinition;
    /// Whether the handler is ready for use.
    fn is_ready(&self) -> bool;
    /// Initializes the handler if necessary.
    fn init(&mut self) -> Result<(), ConvertError>;
    /// Performs the actual file conversion.
    fn do_convert(
        &mut self,
        input_files: &[FileData],
        input_format: &FileFormat,
        output_format: &FileFormat,
    ) -> Result<Vec<FileData>, ConvertError>;

    /// Performs the conversion with the step's sanitized options (what `ctx.options` is in the
    /// browser handlers). Handlers that do not declare options keep the plain [`Self::do_convert`].
    fn do_convert_with_options(
        &mut self,
        input_files: &[FileData],
        input_format: &FileFormat,
        output_format: &FileFormat,
        _options: &ConvertOptions,
    ) -> Result<Vec<FileData>, ConvertError> {
        self.do_convert(input_files, input_format, output_format)
    }
}

/// `stripHandler(handler)`: copies the display-relevant fields of a handler definition.
pub fn strip_handler(handler: &HandlerDefinition) -> HandlerDefinition {
    HandlerDefinition {
        name: handler.name.clone(),
        supported_formats: handler.supported_formats.clone(),
        offload: handler.offload,
        abortable: handler.abortable,
        quality: handler.quality,
    }
}
