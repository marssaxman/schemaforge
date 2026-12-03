pub mod dsl;

use crate::error::Error;
use crate::ir::ast::AstSchema;
use std::path::Path;

pub fn parse_ast_for_path(
    path: &Path,
    source: &str,
) -> Result<AstSchema, Error> {
    match path.extension().and_then(|ext| ext.to_str()) {
        Some("kdl") => crate::ir::ast::parse_kdl(source),
        Some("sf") | Some("schemaforge") => dsl::parse_file(source)
            .map_err(|err| Error::Parse(dsl::format_parse_error(source, &err))),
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
