use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::backend::rust;
use crate::frontend::parse_ast_for_path;
use crate::passes::{lower_logical, plan_scan, resolve_schema};
use crate::Error;

pub fn build(input: &Path) -> Result<PathBuf, Error> {
    let ast = parse_ast_for_path(input, fs::read(input)?)?;
    let schema = resolve_schema::run(&ast)?;
    let logical = lower_logical::run(&schema).map_err(Error::Logical)?;
    let plan = plan_scan::run(&logical).map_err(Error::Plan)?;
    let library = rust::emit(&plan).map_err(Error::Plan)?;

    let name = sanitize_ident(&plan.name.value);
    let output = Path::new("target").join("schemaforge-out").join(&name);
    let manifest = format!(
        "[package]\nname = \"schemaforge_generated_{name}\"\n\
         version = \"0.1.0\"\nedition = \"2021\"\nautobins = false\n\n[workspace]\n",
    );
    fs::create_dir_all(output.join("src"))?;
    write_file(&output.join("src/lib.rs"), library.as_bytes())?;
    write_file(&output.join("Cargo.toml"), manifest.as_bytes())?;
    Ok(output)
}

// Publish complete files on rebuild. The manifest contents are stable for
// a given output directory, so only the library changes between builds.
fn write_file(path: &Path, contents: &[u8]) -> io::Result<()> {
    static NEXT_FILE: AtomicU64 = AtomicU64::new(0);
    loop {
        let serial = NEXT_FILE.fetch_add(1, Ordering::Relaxed);
        let tmp = path.with_extension(format!(
            "{}.{}.tmp",
            std::process::id(),
            serial
        ));
        let mut file =
            match OpenOptions::new().write(true).create_new(true).open(&tmp) {
                Ok(file) => file,
                Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {
                    continue
                }
                Err(err) => return Err(err),
            };
        let written = file.write_all(contents);
        drop(file);
        let result = written.and_then(|()| fs::rename(&tmp, path));
        if result.is_err() {
            let _ = fs::remove_file(&tmp);
        }
        return result;
    }
}

fn sanitize_ident(value: &str) -> String {
    let mut out = String::new();
    for ch in value.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' {
            out.push(ch.to_ascii_lowercase());
        } else {
            out.push('_');
        }
    }

    if out.is_empty() {
        return "generated".to_string();
    }

    let first_is_ok = out
        .chars()
        .next()
        .map(|ch| ch.is_ascii_alphabetic() || ch == '_')
        .unwrap_or(false);
    if first_is_ok {
        out
    } else {
        format!("_{}", out)
    }
}
