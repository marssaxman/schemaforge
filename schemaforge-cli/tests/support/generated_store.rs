use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

pub(super) fn build_and_run_host(
    fixture: &Path,
    schema: &str,
    input_extension: &str,
) {
    let scenario = fixture.file_name().unwrap().to_str().unwrap();
    let scratch = Scratch::new(scenario);
    let input = fixture.join(format!("{schema}.{input_extension}"));
    let build = Command::new(env!("CARGO_BIN_EXE_schemaforge-cli"))
        .current_dir(&scratch.0)
        .arg("build")
        .arg(&input)
        .output()
        .expect("run schemaforge-cli build");
    successful(&build, scenario, "build");

    let relative = String::from_utf8(build.stdout).expect("UTF-8 output path");
    let crate_dir = scratch.0.join(relative.trim_end_matches(['\n', '\r']));
    let tests = crate_dir.join("tests");
    fs::create_dir_all(&tests).expect("create generated crate test directory");
    fs::copy(fixture.join("host.rs"), tests.join("host.rs"))
        .expect("install host test");
    let source = format!("{schema}.schemaforge");
    fs::copy(fixture.join(&source), tests.join(&source))
        .expect("install schema source for host diagnostic checks");
    let host = Command::new(env!("CARGO"))
        .current_dir(&crate_dir)
        .env("CARGO_TARGET_DIR", scratch.0.join("cargo-target"))
        .args(["test", "--offline", "--test", "host"])
        .output()
        .expect("compile and run generated crate host test");
    successful(&host, scenario, "host test");
}

fn successful(output: &Output, scenario: &str, step: &str) {
    assert!(
        output.status.success(),
        "{scenario} {step} failed with {}\n{}\n{}",
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
}

struct Scratch(PathBuf);

impl Scratch {
    fn new(scenario: &str) -> Self {
        static NEXT_DIR: AtomicUsize = AtomicUsize::new(0);
        loop {
            let serial = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "schemaforge-{scenario}-{}-{serial}",
                std::process::id()
            ));
            match fs::create_dir(&path) {
                Ok(()) => return Self(path),
                Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
                }
                Err(err) => {
                    panic!("create test directory {}: {err}", path.display())
                }
            }
        }
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
