//! Registry of the ported handlers available to the native `convert` binary.
//!
//! Only handlers implemented in Rust are registered here. The registration order is
//! alphabetical by handler name (the same order as `handlers/mod.rs`) and is the tie-breaker
//! for format detection and target resolution.

use convert_core::errors::ConvertError;
use convert_core::format_handler::{
    FileFormat, FormatHandler, HandlerDefinition, format_identifier,
};
use convert_core::formats::special_formats;
use convert_core::handlers::audio::AudioHandler;
use convert_core::handlers::bson::BsonHandler;
use convert_core::handlers::curani::CurAniHandler;
use convert_core::handlers::exe_to_bat::ExeToBatHandler;
use convert_core::handlers::html_embed::HtmlEmbedHandler;
use convert_core::handlers::minecraft_lang::MinecraftLangHandler;
use convert_core::handlers::png_webp::PngWebpHandler;
use convert_core::handlers::text_encoding::TextEncodingHandler;
use convert_core::handlers::text_to_source::TextToSourceHandler;
use convert_core::handlers::toon::ToonHandler;
use convert_core::handlers::wavebreak::WavebreakHandler;

/// One `(handler, format)` pair offered by a registered handler.
#[derive(Debug, Clone)]
pub struct FormatChoice {
    /// Index into [`Registry::definitions`] / [`Registry::handlers`].
    pub handler_index: usize,
    /// Handler name (copy of `definitions[handler_index].name`).
    pub handler_name: String,
    /// The handler's own format object.
    pub format: FileFormat,
}

impl FormatChoice {
    /// `image/png(png)`, the graph node identifier of this choice.
    pub fn identifier(&self) -> String {
        format_identifier(&self.format)
    }
}

/// The handlers compiled into the native binary.
pub struct Registry {
    /// Live handler instances, in registration order.
    pub handlers: Vec<Box<dyn FormatHandler>>,
    /// Definitions matching `handlers` (camelCase JSON-ready).
    pub definitions: Vec<HandlerDefinition>,
    /// Initialization error per handler, if it failed to initialize.
    pub init_errors: Vec<Option<String>>,
}

fn create_handlers() -> Vec<Box<dyn FormatHandler>> {
    vec![
        Box::new(AudioHandler::new()),
        Box::new(BsonHandler::new()),
        Box::new(CurAniHandler::new()),
        Box::new(ExeToBatHandler::new()),
        Box::new(HtmlEmbedHandler::new()),
        Box::new(MinecraftLangHandler::new()),
        Box::new(PngWebpHandler::new()),
        Box::new(TextEncodingHandler::new()),
        Box::new(TextToSourceHandler::new()),
        Box::new(ToonHandler::new()),
        Box::new(WavebreakHandler::new()),
    ]
}

impl Registry {
    /// Creates the ported handlers and initializes them eagerly.
    ///
    /// Every ported handler has a trivial `init()`. Mirroring `main.ts`'s `replaceDefinition`,
    /// a handler that fails to initialize keeps an empty format list so the graph never routes
    /// through it.
    pub fn new() -> Self {
        let mut handlers = create_handlers();
        let mut definitions = Vec::with_capacity(handlers.len());
        let mut init_errors = Vec::with_capacity(handlers.len());

        for handler in handlers.iter_mut() {
            let mut definition = handler.definition().clone();
            if !handler.is_ready() {
                let outcome = match handler.init() {
                    Ok(()) if handler.is_ready() => Ok(()),
                    Ok(()) => Err(ConvertError::general("Not ready after init.")),
                    Err(error) => Err(error),
                };
                match outcome {
                    Ok(()) => {
                        definition = handler.definition().clone();
                        init_errors.push(None);
                    }
                    Err(error) => {
                        definition.supported_formats = Some(Vec::new());
                        init_errors.push(Some(format!("{}: {}", error.name(), error.message())));
                    }
                }
            } else {
                init_errors.push(None);
            }
            definitions.push(definition);
        }

        Self {
            handlers,
            definitions,
            init_errors,
        }
    }

    /// Index of a handler by its exact name.
    pub fn handler_index(&self, name: &str) -> Option<usize> {
        self.definitions.iter().position(|d| d.name == name)
    }

    /// The handler's current supported formats.
    pub fn handler_formats(&self, index: usize) -> Vec<FileFormat> {
        self.handlers[index]
            .definition()
            .supported_formats
            .clone()
            .unwrap_or_default()
    }

    /// Makes sure the handler is ready before a conversion step uses it.
    pub fn ensure_initialized(&mut self, index: usize) -> Result<(), ConvertError> {
        let handler = &mut self.handlers[index];
        if !handler.is_ready() {
            handler.init()?;
            if !handler.is_ready() {
                return Err(ConvertError::general("Not ready after init."));
            }
        }
        Ok(())
    }

    /// Every `(handler, format)` choice, in registration order, excluding the special ANY format.
    pub fn all_choices(&self) -> Vec<FormatChoice> {
        let any = special_formats::any();
        let mut choices = Vec::new();
        for index in 0..self.handlers.len() {
            let name = self.definitions[index].name.clone();
            for format in self.handler_formats(index) {
                if format.mime == any.mime && format.format == any.format {
                    continue;
                }
                if format.mime.is_empty() {
                    continue;
                }
                choices.push(FormatChoice {
                    handler_index: index,
                    handler_name: name.clone(),
                    format,
                });
            }
        }
        choices
    }

    /// Choices that can be converted **from** (`format.from == true`).
    pub fn from_choices(&self) -> Vec<FormatChoice> {
        self.all_choices()
            .into_iter()
            .filter(|choice| choice.format.from)
            .collect()
    }

    /// Choices that can be converted **to** (`format.to == true`).
    pub fn to_choices(&self) -> Vec<FormatChoice> {
        self.all_choices()
            .into_iter()
            .filter(|choice| choice.format.to)
            .collect()
    }
}

impl Default for Registry {
    fn default() -> Self {
        Self::new()
    }
}
