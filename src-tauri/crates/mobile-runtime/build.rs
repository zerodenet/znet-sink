use std::fs;
use std::path::PathBuf;

const RELATIVE_CORE_MANIFEST: &str = "../../../../core/Cargo.toml";

fn main() {
    let manifest_dir =
        PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR missing"));
    let core_manifest = manifest_dir.join(RELATIVE_CORE_MANIFEST);
    println!("cargo:rerun-if-changed={RELATIVE_CORE_MANIFEST}");

    let content = fs::read_to_string(&core_manifest).unwrap_or_else(|error| {
        panic!(
            "failed to read local Zero Core manifest {RELATIVE_CORE_MANIFEST}: {}",
            error.kind()
        )
    });
    let version = extract_workspace_version(&content).unwrap_or_else(|| {
        panic!("failed to extract [workspace.package] version from {RELATIVE_CORE_MANIFEST}")
    });
    println!("cargo:rustc-env=ZERO_CORE_VERSION={version}");
}

fn extract_workspace_version(content: &str) -> Option<String> {
    let mut in_workspace_package = false;
    for raw_line in content.lines() {
        let line = raw_line.trim();
        if line.starts_with('[') && line.ends_with(']') {
            in_workspace_package = line == "[workspace.package]";
            continue;
        }
        if !in_workspace_package || line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(rest) = line.strip_prefix("version") {
            let rest = rest.trim_start();
            if let Some(value) = rest.strip_prefix('=') {
                let value = value.trim().trim_matches('"').trim_matches('\'');
                if !value.is_empty() {
                    return Some(value.to_owned());
                }
            }
        }
    }
    None
}
