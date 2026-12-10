use std::collections::BTreeSet;
use std::fmt::Write;
use std::fs;
use std::ops::Range;
use std::path::{Path, PathBuf};

use kdl::KdlDocument;
use schemaforge::ir::ast::{self, Document};

/// The structured portion of a parser diagnostic covered by a golden.
#[derive(Debug, PartialEq, Eq)]
pub struct Diagnostic {
    pub span: Range<usize>,
    pub cause: String,
}

impl Diagnostic {
    fn read(text: &str, input_len: usize) -> Result<Self, String> {
        let mut lines = text.lines();
        let span = lines.next().and_then(|line| line.strip_prefix("span "));
        let cause = lines.next().and_then(|line| line.strip_prefix("cause "));
        let (Some(span), Some(cause), None) = (span, cause, lines.next())
        else {
            return Err(
                "expected two lines: span START..END and cause MESSAGE".into(),
            );
        };
        let (start, end) = span
            .split_once("..")
            .and_then(|(start, end)| {
                Some((start.parse().ok()?, end.parse().ok()?))
            })
            .ok_or_else(|| format!("invalid byte span {span:?}"))?;
        if start > end || end > input_len {
            return Err(format!(
                "invalid half-open span {span} for a {input_len}-byte input"
            ));
        }
        if cause.trim().is_empty() {
            return Err("diagnostic cause is empty".into());
        }
        Ok(Self {
            span: start..end,
            cause: cause.into(),
        })
    }

    fn render(&self) -> String {
        format!(
            "span {}..{}\ncause {}\n",
            self.span.start, self.span.end, self.cause
        )
    }
}

pub struct Fixture {
    path: PathBuf,
    source: Vec<u8>,
    expected_path: PathBuf,
    expected: String,
}

pub fn fixture_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata/parser")
}

/// Load all cases, or select relative source paths and directory prefixes.
/// The pair inventory is checked across the corpus before selection.
pub fn load_fixtures(
    root: &Path,
    selectors: &[&str],
) -> Result<Vec<Fixture>, String> {
    let mut files = BTreeSet::new();
    collect_files(root, Path::new(""), &mut files)?;
    let pairs = fixture_pairs(&files)?;
    if pairs.is_empty() {
        return Err(format!("no parser fixtures under {}", root.display()));
    }
    for selector in selectors {
        if !pairs.iter().any(|(path, _)| path.starts_with(selector)) {
            return Err(format!("no parser fixtures match {selector:?}"));
        }
    }

    pairs
        .into_iter()
        .filter(|(path, _)| {
            selectors.is_empty()
                || selectors.iter().any(|selector| path.starts_with(selector))
        })
        .map(|(path, expected_path)| read_fixture(root, path, expected_path))
        .collect()
}

/// Compare parser results in fixture order. The adapter receives the original
/// source bytes, including byte sequences that cannot be represented as UTF-8.
pub fn compare_fixtures(
    fixtures: &[Fixture],
    mut parse: impl FnMut(&Path, &[u8]) -> Result<Document, Diagnostic>,
) -> Result<(), String> {
    let mut failures = Vec::new();
    for fixture in fixtures {
        let (kind, actual) = match parse(&fixture.path, &fixture.source) {
            Ok(tree) => match structural_kdl(&tree) {
                Ok(text) => ("AST", text),
                Err(error) => {
                    failures
                        .push(format!("{}: {error}", fixture.path.display()));
                    continue;
                }
            },
            Err(diagnostic) => ("diagnostic", diagnostic.render()),
        };

        if actual != fixture.expected {
            let expected_label = fixture.expected_path.display().to_string();
            let actual_label = format!("{} ({kind})", fixture.path.display());
            failures.push(line_diff(
                &expected_label,
                &actual_label,
                &fixture.expected,
                &actual,
            ));
        }
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(failures.join("\n"))
    }
}

fn collect_files(
    root: &Path,
    directory: &Path,
    files: &mut BTreeSet<PathBuf>,
) -> Result<(), String> {
    let path = root.join(directory);
    for entry in fs::read_dir(&path)
        .map_err(|error| format!("{}: {error}", path.display()))?
    {
        let entry =
            entry.map_err(|error| format!("{}: {error}", path.display()))?;
        let relative = directory.join(entry.file_name());
        let kind = entry
            .file_type()
            .map_err(|error| format!("{}: {error}", relative.display()))?;
        if kind.is_dir() {
            collect_files(root, &relative, files)?;
        } else if kind.is_file() {
            files.insert(relative);
        }
    }
    Ok(())
}

fn fixture_pairs(
    files: &BTreeSet<PathBuf>,
) -> Result<Vec<(PathBuf, PathBuf)>, String> {
    let mut pairs = Vec::new();
    let mut errors = Vec::new();
    for path in files {
        let Some(filename) = path.file_name().and_then(|name| name.to_str())
        else {
            continue;
        };
        if filename.ends_with(".schemaforge") {
            let ast = path.with_extension("ast.kdl");
            let diagnostic = path.with_extension("err.txt");
            match (files.contains(&ast), files.contains(&diagnostic)) {
                (true, false) => pairs.push((path.clone(), ast)),
                (false, true) => pairs.push((path.clone(), diagnostic)),
                (true, true) => errors
                    .push(format!("{} has both expectations", path.display())),
                (false, false) => errors
                    .push(format!("{} has no expectation", path.display())),
            }
        } else if let Some(stem) = filename
            .strip_suffix(".ast.kdl")
            .or_else(|| filename.strip_suffix(".err.txt"))
        {
            let source = path.with_file_name(format!("{stem}.schemaforge"));
            if !files.contains(&source) {
                errors.push(format!(
                    "{} has no source {}",
                    path.display(),
                    source.display()
                ));
            }
        }
    }
    if errors.is_empty() {
        Ok(pairs)
    } else {
        Err(errors.join("\n"))
    }
}

fn read_fixture(
    root: &Path,
    path: PathBuf,
    expected_path: PathBuf,
) -> Result<Fixture, String> {
    let source = fs::read(root.join(&path))
        .map_err(|error| format!("{}: {error}", path.display()))?;
    let text = fs::read_to_string(root.join(&expected_path))
        .map_err(|error| format!("{}: {error}", expected_path.display()))?;

    let expected = if expected_path.extension().is_some_and(|ext| ext == "kdl")
    {
        let tree = ast::parse_kdl(&text)
            .map_err(|error| format!("{}: {error}", expected_path.display()))?;
        let canonical = structural_kdl(&tree)
            .map_err(|error| format!("{}: {error}", expected_path.display()))?;
        if text != canonical {
            return Err(line_diff(
                &expected_path.display().to_string(),
                "canonical span-free AST",
                &text,
                &canonical,
            ));
        }
        text
    } else {
        Diagnostic::read(&text, source.len())
            .map_err(|error| format!("{}: {error}", expected_path.display()))?
            .render()
    };
    Ok(Fixture {
        path,
        source,
        expected_path,
        expected,
    })
}

fn structural_kdl(tree: &Document) -> Result<String, String> {
    let printed = ast::print_kdl(tree);
    let mut kdl: KdlDocument = printed
        .parse()
        .map_err(|error| format!("could not read printed AST KDL: {error}"))?;
    if strip_spans(&mut kdl) {
        // The AST codec restores canonical layout and literal escapes after
        // removing metadata from the KDL nodes.
        let tree = ast::parse_kdl(&kdl.to_string()).map_err(|error| {
            format!("could not read span-free AST: {error}")
        })?;
        Ok(ast::print_kdl(&tree))
    } else {
        Ok(printed)
    }
}

fn strip_spans(document: &mut KdlDocument) -> bool {
    let mut changed = false;
    for node in document.nodes_mut() {
        let entries = node.entries_mut();
        let len = entries.len();
        entries.retain(|entry| {
            entry.name().map(|name| name.value()) != Some("span")
        });
        changed |= entries.len() != len;
        if let Some(children) = node.children_mut() {
            changed |= strip_spans(children);
        }
    }
    changed
}

fn line_diff(
    expected_label: &str,
    actual_label: &str,
    expected: &str,
    actual: &str,
) -> String {
    let before: Vec<_> = expected.split_inclusive('\n').collect();
    let after: Vec<_> = actual.split_inclusive('\n').collect();
    let prefix = before
        .iter()
        .zip(&after)
        .take_while(|(a, b)| a == b)
        .count();
    let suffix = before[prefix..]
        .iter()
        .rev()
        .zip(after[prefix..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let removed = &before[prefix..before.len() - suffix];
    let added = &after[prefix..after.len() - suffix];
    let old_line = prefix + usize::from(!removed.is_empty());
    let new_line = prefix + usize::from(!added.is_empty());
    let mut output = format!(
        "--- {expected_label}\n+++ {actual_label}\n@@ -{old_line},{} +{new_line},{} @@\n",
        removed.len(), added.len(),
    );
    for (marker, lines) in [('-', removed), ('+', added)] {
        for line in lines {
            if let Some(line) = line.strip_suffix('\n') {
                writeln!(output, "{marker}{line}").unwrap();
            } else {
                writeln!(
                    output,
                    "{marker}{line}\n\\ No newline at end of input"
                )
                .unwrap();
            }
        }
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inventory_reports_missing_duplicate_and_orphan_expectations() {
        let files = [
            "missing.schemaforge",
            "duplicates.schemaforge",
            "duplicates.ast.kdl",
            "duplicates.err.txt",
            "orphan.ast.kdl",
        ]
        .into_iter()
        .map(PathBuf::from)
        .collect();
        let error = fixture_pairs(&files).unwrap_err();
        assert_eq!(
            error,
            concat!(
                "duplicates.schemaforge has both expectations\n",
                "missing.schemaforge has no expectation\n",
                "orphan.ast.kdl has no source orphan.schemaforge",
            )
        );
    }

    #[test]
    fn structural_comparison_keeps_span_like_text_and_kdl_escapes() {
        let kdl = concat!(
            "document {\n",
            "    dialect 1 span=\"0..10\"\n",
            "    schema span=\"11..70\" {\n",
            "        name \"sample\" span=\"18..24\"\n",
            "        query {\n",
            "            name \"read\"\n",
            "            parameters\n",
            "            result {\n",
            "                named-type {\n",
            "                    name \"text\"\n",
            "                }\n",
            "            }\n",
            "            body {\n",
            "                text \"span=literal\\u{0}\" span=\"50..70\"\n",
            "            }\n",
            "        }\n",
            "    }\n",
            "}\n",
        );
        let ast = ast::parse_kdl(kdl).unwrap();
        let printed = structural_kdl(&ast).unwrap();
        assert!(printed.contains(r#"text "span=literal\u{0}""#));
        assert!(!printed.contains(r#"span=""#));
    }
}
