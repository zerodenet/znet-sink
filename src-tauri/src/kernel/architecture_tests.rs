//! Architecture enforcement tests preventing business layers from bypassing
//! [`KernelRegistry`](super::KernelRegistry) with hardcoded `ZeroAdapter::new()` calls.

use std::fs;
use std::path::{Path, PathBuf};

fn collect_rust_sources(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_rust_sources(&path, out);
        } else if path.extension().and_then(|ext| ext.to_str()) == Some("rs") {
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if !name.ends_with("_tests.rs") && name != "tests.rs" {
                out.push(path);
            }
        }
    }
}

/// Strip everything after an inline `#[cfg(test)]` module header so unit tests
/// inside production files may still reference concrete adapters directly when
/// testing Zero-specific behavior, while all production code stays decoupled.
fn production_prefix(source: &str) -> &str {
    if let Some(index) = source.find("\n#[cfg(test)]\nmod ") {
        &source[..index]
    } else if let Some(index) = source.find("\r\n#[cfg(test)]\r\nmod ") {
        &source[..index]
    } else {
        source
    }
}

#[test]
fn business_layers_never_instantiate_zero_adapter_directly() {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let src_root = manifest_dir.join("src");
    let guarded_dirs = [
        "commands",
        "services",
        "capture",
        "configuration",
        "runtime_host",
    ];

    let mut violations = Vec::new();
    for dir_name in guarded_dirs {
        let mut files = Vec::new();
        collect_rust_sources(&src_root.join(dir_name), &mut files);
        for file in files {
            let content = fs::read_to_string(&file).expect("read rust source file");
            let prod = production_prefix(&content);
            for (line_idx, line) in prod.lines().enumerate() {
                let trimmed = line.trim();
                if trimmed.starts_with("//") {
                    continue;
                }
                if trimmed.contains("ZeroAdapter::new(")
                    || trimmed.contains("crate::kernel::zero::ZeroAdapter")
                    || trimmed.contains("crate::kernel::zero::adapter::ZeroAdapter")
                {
                    let rel = file.strip_prefix(&src_root).unwrap_or(&file);
                    violations.push(format!("{}:{}: {}", rel.display(), line_idx + 1, trimmed));
                }
            }
        }
    }

    assert!(
        violations.is_empty(),
        "Production code outside src/kernel/ must dispatch through AppState::active_kernel() \
         instead of hardcoding ZeroAdapter:\n{}",
        violations.join("\n")
    );
}
