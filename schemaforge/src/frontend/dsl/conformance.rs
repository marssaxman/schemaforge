use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;

use super::{parse_file, ParseError, Parser};

#[test]
fn production_parser_matches_the_independent_grammar_probes() {
    let inventory: Value = serde_json::from_str(include_str!(
        "../../../testdata/parser/grammar_probes.json"
    ))
    .expect("read the shared grammar probes");
    let mut failures = Vec::new();
    for (group, accepted) in [("accept", true), ("reject", false)] {
        for probe in inventory[group].as_array().expect("probe list") {
            let name = probe["name"].as_str().expect("probe name");
            let start = probe["start"].as_str().expect("start production");
            let source = probe["source"].as_str().expect("probe source");
            let result = parse_probe(start, source);
            match result {
                Ok(()) if !accepted => failures
                    .push(format!("{name} ({start}): expected rejection")),
                Err(error) if accepted => {
                    failures.push(format!("{name} ({start}): {error}"))
                }
                _ => {}
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

fn parse_probe(start: &str, source: &str) -> Result<(), ParseError> {
    if start == "document" {
        return parse_file(source).map(|_| ());
    }
    let mut parser = Parser::new(source.as_bytes())?;
    match start {
        "expr" => {
            parser.expression()?;
        }
        "statement" => {
            parser.statement()?;
        }
        "block_body" => {
            while parser.peek().is_some() {
                parser.statement()?;
            }
        }
        "type_decl" | "proc_decl" => {
            let keyword = if start == "type_decl" {
                super::Kind::Type
            } else {
                super::Kind::Proc
            };
            if !parser.at(&keyword) {
                return Err(parser.error("expected the probe declaration"));
            }
            parser.declaration()?;
        }
        _ => panic!("unrecognized probe start production {start}"),
    }
    if parser.peek().is_some() {
        return Err(parser.error("unexpected token after the grammar probe"));
    }
    Ok(())
}

#[test]
fn production_parser_accepts_public_examples_and_schema_snippets() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("workspace root");
    let mut failures = Vec::new();

    let examples = files(&root.join("examples"), "schemaforge");
    let example_count = examples.len();
    assert!(example_count > 0, "discovered no public examples");
    for path in examples {
        let source = fs::read(&path).expect("read schema example");
        if let Err(error) = parse_file(source) {
            failures.push(format!("{}: {error}", path.display()));
        }
    }

    let mut docs = vec![root.join("README.md")];
    docs.extend(files(&root.join("docs"), "md"));
    let mut snippet_count = 0;
    for path in docs {
        let contents = fs::read_to_string(&path).expect("read documentation");
        for (line, source) in schema_snippets(&contents) {
            snippet_count += 1;
            if let Err(error) = parse_file(source) {
                failures.push(format!("{}:{line}: {error}", path.display()));
            }
        }
    }
    assert!(snippet_count > 0, "discovered no documentation schemas");
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    println!("Parsed {example_count} public examples and {snippet_count} documentation schemas");
}

fn files(directory: &Path, extension: &str) -> Vec<PathBuf> {
    let mut result = Vec::new();
    for entry in fs::read_dir(directory).expect("read source directory") {
        let entry = entry.expect("read directory entry");
        let path = entry.path();
        if entry.file_type().expect("entry type").is_dir() {
            result.extend(files(&path, extension));
        } else if path.extension().is_some_and(|ext| ext == extension) {
            result.push(path);
        }
    }
    result.sort();
    result
}

fn schema_snippets(contents: &str) -> Vec<(usize, String)> {
    let mut snippets = Vec::new();
    let mut lines = contents.split_inclusive('\n').enumerate();
    while let Some((line, text)) = lines.next() {
        let Some(tag) = text.trim_end().strip_prefix("```") else {
            continue;
        };
        if !tag
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '_' || ch == '-')
        {
            continue;
        }

        let mut body = String::new();
        let mut closed = false;
        for (_, text) in lines.by_ref() {
            if text.trim_end() == "```" {
                closed = true;
                break;
            }
            body.push_str(text);
        }
        if closed
            && matches!(tag, "text" | "schemaforge")
            && has_schema_header(&body)
        {
            snippets.push((line + 2, body));
        }
    }
    snippets
}

fn has_schema_header(source: &str) -> bool {
    source
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty() && !line.starts_with("//"))
        .and_then(|line| {
            line.split(|ch: char| !ch.is_alphanumeric() && ch != '_')
                .next()
        })
        .is_some_and(|word| matches!(word, "dialect" | "schema"))
}
