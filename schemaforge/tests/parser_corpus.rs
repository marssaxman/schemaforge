#[path = "support/parser_corpus.rs"]
mod parser_corpus;

use std::path::Path;

use parser_corpus::{
    compare_fixtures, fixture_root, load_fixtures, Diagnostic,
};
use schemaforge::ir::ast::{Document, Schema, Spanned};

#[test]
fn validate_parser_corpus() {
    let filter = std::env::var("SCHEMAFORGE_PARSER_FILTER").unwrap_or_default();
    let selectors: Vec<_> = filter
        .split(',')
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .collect();
    let fixtures = load_fixtures(&fixture_root(), &selectors)
        .unwrap_or_else(|error| panic!("{error}"));
    println!("Validated {} parser fixture pairs", fixtures.len());
}

#[test]
fn comparison_passes_original_bytes_to_the_parser_adapter() {
    let fixtures = load_fixtures(
        &fixture_root(),
        &[
            "source/ascii-whitespace-crlf.schemaforge",
            "source/invalid-utf8-in-comment.schemaforge",
            "source/utf8-bom.schemaforge",
        ],
    )
    .unwrap();
    compare_fixtures(&fixtures, |path, bytes| {
        match path.file_name().and_then(|name| name.to_str()).unwrap() {
            "ascii-whitespace-crlf.schemaforge" => {
                assert_eq!(
                    bytes,
                    "// préface ☃\r\n \tdialect\t1;// header\r\n\tschema line_endings;\r\n// fin λ"
                        .as_bytes(),
                );
                Ok(document("line_endings"))
            }
            "invalid-utf8-in-comment.schemaforge" => {
                assert_eq!(bytes, b"dialect 1;\nschema example;\n// before \xff after\n");
                Err(Diagnostic {
                    span: 37..38,
                    cause: "invalid UTF-8".into(),
                })
            }
            "utf8-bom.schemaforge" => {
                assert_eq!(bytes, b"\xef\xbb\xbfdialect 1;\nschema example;\n");
                Err(Diagnostic {
                    span: 0..3,
                    cause: "leading UTF-8 BOM".into(),
                })
            }
            _ => panic!("unexpected fixture {}", path.display()),
        }
    })
    .unwrap();
}

#[test]
fn comparison_reports_ast_and_diagnostic_diffs_in_fixture_order() {
    let fixtures = load_fixtures(
        &fixture_root(),
        &[
            "headers/missing-dialect.schemaforge",
            "headers/minimal.schemaforge",
        ],
    )
    .unwrap();
    let diff = compare_fixtures(&fixtures, |path, _| {
        if path == Path::new("headers/minimal.schemaforge") {
            Ok(document("wrong"))
        } else {
            Err(Diagnostic {
                span: 0..5,
                cause: "expected the dialect header".into(),
            })
        }
    })
    .unwrap_err();
    assert_eq!(
        diff,
        concat!(
            "--- headers/minimal.ast.kdl\n",
            "+++ headers/minimal.schemaforge (AST)\n",
            "@@ -4,1 +4,1 @@\n",
            "-        name \"bare\"\n",
            "+        name \"wrong\"\n\n",
            "--- headers/missing-dialect.err.txt\n",
            "+++ headers/missing-dialect.schemaforge (diagnostic)\n",
            "@@ -1,1 +1,1 @@\n",
            "-span 0..6\n",
            "+span 0..5\n",
        )
    );
}

fn document(name: &str) -> Document {
    Document {
        dialect_span: Some(0..1),
        schema: Spanned {
            value: Schema {
                name: Spanned {
                    value: name.into(),
                    span: Some(1..2),
                },
                declarations: Vec::new(),
            },
            span: Some(1..2),
        },
    }
}
