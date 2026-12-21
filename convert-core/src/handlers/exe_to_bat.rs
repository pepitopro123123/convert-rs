//! Port of `src/handlers/exeToBat.ts`: wraps an EXE's bytes in a certutil batch script.

use crate::base64::append_base64;
use crate::common::strip_ext;
use crate::errors::ConvertError;
use crate::format_handler::{FileData, FileFormat, FormatHandler, HandlerDefinition};
use crate::formats;

const EXE_MIME: &str = "application/vnd.microsoft.portable-executable";

/// `generateBatchWrapper(exeName, payload)` written directly into `out`.
fn append_batch_wrapper(out: &mut Vec<u8>, exe_name: &str, payload: &[u8]) {
    let out_exe_name = exe_name.replace('%', "%%");
    let prefix = format!(
        r#"@echo off
setlocal

:: Auto-generated EXE-embedded batch
:: Reconstructs and runs {exe_name}

set "outExe=%TEMP%\{out_exe_name}.exe"
set "b64file=%TEMP%\payload.b64"
set "selfBat=%~f0"

echo Extracting payload to %b64file%...

:: Clean up existing files
if exist "%b64file%" del "%b64file%"
if exist "%outExe%" del "%outExe%"

:: Fast extraction using PowerShell
:: Paths go through the environment, so quotes in them cannot break the PowerShell command
powershell -NoProfile -Command "$lines = Get-Content -LiteralPath $env:selfBat; $start = $lines.IndexOf('-----BEGIN PAYLOAD-----') + 1; $end = $lines.IndexOf('-----END PAYLOAD-----'); $payload = $lines[$start..($end-1)]; Set-Content -LiteralPath $env:b64file -Value $payload -Encoding ASCII"

:: Debug: Check if payload was extracted
if exist "%b64file%" (
  echo Payload extracted successfully
  for %%i in ("%b64file%") do echo Payload size: %%~zi bytes
) else (
  echo ERROR: Payload extraction failed
  exit /b 1
)

echo Decoding using certutil...
certutil -decode "%b64file%" "%outExe%"

:: Debug: Check certutil result
if %errorlevel% equ 0 (
  echo Certutil decoding successful
) else (
  echo ERROR: Certutil failed with error code %errorlevel%
  echo Checking payload content...
  type "%b64file%" | find /C "TV" >nul
  if errorlevel 1 (
    echo ERROR: Payload does not appear to be valid base64
  ) else (
    echo Payload appears to be base64 but certutil failed
  )
)

if exist "%outExe%" (
  echo Running %outExe%...
  start "" "%outExe%"
) else (
  echo ERROR: reconstruction failed.
)

exit /b 0

-----BEGIN PAYLOAD-----
"#
    );
    out.extend_from_slice(prefix.as_bytes());
    append_base64(payload, out);
    out.extend_from_slice(b"\n-----END PAYLOAD-----");
}

/// Port of `exeToBatHandler`.
pub struct ExeToBatHandler {
    definition: HandlerDefinition,
    ready: bool,
}

impl ExeToBatHandler {
    /// Creates the handler in its uninitialized state.
    pub fn new() -> Self {
        let supported = vec![
            formats::exe().builder("exe").from(),
            formats::batch().builder("bat").lossless().to(),
        ];
        Self {
            definition: HandlerDefinition::with_formats("exeToBat", supported),
            ready: false,
        }
    }
}

impl Default for ExeToBatHandler {
    fn default() -> Self {
        Self::new()
    }
}

impl FormatHandler for ExeToBatHandler {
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
        if input_format.mime != EXE_MIME || output_format.mime != formats::batch().mime {
            return Err(ConvertError::type_error(
                "This handler only supports EXE to BAT conversion",
            ));
        }

        let mut results = Vec::with_capacity(input_files.len());
        for file in input_files {
            let exe_name = strip_ext(&file.name);
            let bat_name = format!("{exe_name}.bat");
            let mut bat_bytes =
                Vec::with_capacity(file.bytes.len().div_ceil(3) * 4 + 2_048 + exe_name.len() * 2);
            append_batch_wrapper(&mut bat_bytes, exe_name, &file.bytes);
            results.push(FileData {
                name: bat_name,
                path: None,
                bytes: bat_bytes,
            });
        }
        Ok(results)
    }
}
