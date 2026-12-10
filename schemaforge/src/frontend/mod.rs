mod diagnostic;
pub mod dsl;
pub mod prototype;

use crate::error::Error;
use crate::ir::ast::{self, Document};
use std::path::Path;

/// Parse a Schemaforge source file or a serialized syntax tree.
///
/// Source inputs use the original bytes so encoding diagnostics retain their
/// offsets even when the input cannot be decoded.
pub fn parse_ast_for_path(
    path: &Path,
    source: impl AsRef<[u8]>,
) -> Result<Document, Error> {
    let source = source.as_ref();
    match input_format(path)? {
        InputFormat::Kdl => ast::parse_kdl(dsl::decode_utf8(source)?),
        InputFormat::Source => Ok(dsl::parse_file(source)?),
    }
}

enum InputFormat {
    Kdl,
    Source,
}

fn input_format(path: &Path) -> Result<InputFormat, Error> {
    match path.extension().and_then(|ext| ext.to_str()) {
        Some("kdl") => Ok(InputFormat::Kdl),
        Some("sf") | Some("schemaforge") => Ok(InputFormat::Source),
        Some(ext) => Err(Error::Parse(format!(
            "unsupported input extension '.{}' (expected .kdl, .sf, or .schemaforge)",
            ext
        ))),
        None => Err(Error::Parse(
            "input path must have an extension (.kdl, .sf, or .schemaforge)"
                .to_string(),
        )),
    }
}
