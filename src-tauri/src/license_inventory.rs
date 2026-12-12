//! Public dependency notices generated for this exact Rust target/profile.
//! No kernel query or runtime permission is required to inspect license materials.
//!
//! Desktop and iOS embed `$OUT_DIR/license-inventory.rust.json` directly.
//! Android uses `assets/license-inventory.native.json` as the single packaged
//! authority (saving ~3.63 MiB of uncompressed `.rodata` duplication) and pins
//! only the 64-byte build-time SHA-256 digest to fail closed on any drift.

#[cfg(not(target_os = "android"))]
pub fn embedded_snapshot() -> serde_json::Value {
    serde_json::from_str(include_str!(concat!(
        env!("OUT_DIR"),
        "/license-inventory.rust.json"
    )))
    .expect("build-validated license inventory")
}

#[cfg(target_os = "android")]
pub fn expected_build_rust_sha256() -> &'static str {
    include_str!(concat!(env!("OUT_DIR"), "/license-inventory.rust.sha256"))
}

#[cfg(any(target_os = "android", test))]
fn write_canonical_json(value: &serde_json::Value, out: &mut Vec<u8>) -> Result<(), &'static str> {
    match value {
        serde_json::Value::Object(map) => {
            out.push(b'{');
            let mut entries: Vec<(&String, &serde_json::Value)> = map.iter().collect();
            entries.sort_by(|(a, _), (b, _)| a.cmp(b));
            for (idx, (k, v)) in entries.into_iter().enumerate() {
                if idx > 0 {
                    out.push(b',');
                }
                let key_json =
                    serde_json::to_vec(k).map_err(|_| "license-canonical-key-serialize-failed")?;
                out.extend_from_slice(&key_json);
                out.push(b':');
                write_canonical_json(v, out)?;
            }
            out.push(b'}');
            Ok(())
        }
        serde_json::Value::Array(items) => {
            out.push(b'[');
            for (idx, item) in items.iter().enumerate() {
                if idx > 0 {
                    out.push(b',');
                }
                write_canonical_json(item, out)?;
            }
            out.push(b']');
            Ok(())
        }
        other => {
            let encoded =
                serde_json::to_vec(other).map_err(|_| "license-canonical-value-serialize-failed")?;
            out.extend_from_slice(&encoded);
            Ok(())
        }
    }
}

#[cfg(any(target_os = "android", test))]
fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    format!("{:x}", Sha256::digest(bytes))
}

#[cfg(any(target_os = "android", test))]
fn is_rust_inventory_entry(entry: &serde_json::Value) -> bool {
    match entry.get("ecosystem").and_then(serde_json::Value::as_str) {
        Some("cargo") => true,
        Some("platform") => {
            entry.get("source").and_then(serde_json::Value::as_str)
                == Some("rust-toolchain:selected-target")
        }
        _ => false,
    }
}

/// Derive the exact Rust target license inventory from Android's single-source
/// packaged `assets/license-inventory.native.json`, verifying both the merged
/// `cargo-inventory` SHA-256 and the required build-time canonical SHA-256.
/// Fails closed on any missing provenance, unresolved text, or byte mismatch.
#[cfg(any(target_os = "android", test))]
pub(crate) fn derive_rust_snapshot_from_native(
    native: &serde_json::Value,
    expected_build_sha256: &str,
) -> Result<serde_json::Value, &'static str> {
    if expected_build_sha256.len() != 64
        || !expected_build_sha256
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
    {
        return Err("rust-inventory-build-digest-invalid");
    }

    if native.get("schemaVersion").and_then(serde_json::Value::as_u64) != Some(1) {
        return Err("native-inventory-schema-invalid");
    }
    let target = native
        .get("target")
        .filter(|v| v.is_object())
        .ok_or("native-inventory-target-missing")?;
    if target.get("platform").and_then(serde_json::Value::as_str) != Some("android") {
        return Err("native-inventory-platform-mismatch");
    }
    let provenance = native
        .get("provenance")
        .filter(|v| v.is_object())
        .ok_or("native-inventory-provenance-missing")?;
    let inventories = provenance
        .get("inventories")
        .and_then(serde_json::Value::as_array)
        .ok_or("native-inventory-provenance-list-missing")?;
    let mut cargo_provs = inventories.iter().filter(|inv| {
        inv.get("kind").and_then(serde_json::Value::as_str) == Some("cargo-target-resolve")
    });
    let cargo_provenance = cargo_provs
        .next()
        .ok_or("native-inventory-cargo-provenance-missing")?;
    if cargo_provs.next().is_some() {
        return Err("native-inventory-cargo-provenance-ambiguous");
    }
    let inputs = provenance
        .get("inputs")
        .and_then(serde_json::Value::as_array)
        .ok_or("native-inventory-inputs-missing")?;
    let mut cargo_digests = inputs.iter().filter(|item| {
        item.get("label").and_then(serde_json::Value::as_str) == Some("cargo-inventory")
    });
    let expected_native_cargo_sha256 = cargo_digests
        .next()
        .and_then(|item| item.get("sha256"))
        .and_then(serde_json::Value::as_str)
        .ok_or("native-inventory-cargo-digest-missing")?;
    if cargo_digests.next().is_some() {
        return Err("native-inventory-cargo-digest-ambiguous");
    }

    let all_entries = native
        .get("entries")
        .and_then(serde_json::Value::as_array)
        .ok_or("native-inventory-entries-missing")?;
    let all_texts = native
        .get("texts")
        .and_then(serde_json::Value::as_array)
        .ok_or("native-inventory-texts-missing")?;
    let all_gaps = native
        .get("gaps")
        .and_then(serde_json::Value::as_array)
        .ok_or("native-inventory-gaps-missing")?;

    let mut rust_entries = Vec::new();
    let mut referenced_text_ids = std::collections::BTreeSet::<String>::new();
    for entry in all_entries {
        if !is_rust_inventory_entry(entry) {
            continue;
        }
        for field in ["licenseTextIds", "noticeTextIds"] {
            let ids = entry
                .get(field)
                .and_then(serde_json::Value::as_array)
                .ok_or("rust-entry-material-refs-missing")?;
            for id in ids {
                let id_str = id
                    .as_str()
                    .ok_or("rust-entry-material-ref-invalid")?;
                referenced_text_ids.insert(id_str.to_owned());
            }
        }
        rust_entries.push(entry.clone());
    }

    let mut rust_texts = Vec::new();
    let mut resolved_text_ids = std::collections::BTreeSet::<String>::new();
    for text in all_texts {
        let Some(id) = text.get("id").and_then(serde_json::Value::as_str) else {
            continue;
        };
        if referenced_text_ids.contains(id) {
            let body = text
                .get("text")
                .and_then(serde_json::Value::as_str)
                .ok_or("rust-text-body-invalid")?;
            let actual_hash = sha256_hex(body.as_bytes());
            if text.get("sha256").and_then(serde_json::Value::as_str) != Some(actual_hash.as_str())
                || id != format!("sha256-{actual_hash}")
            {
                return Err("rust-text-digest-mismatch");
            }
            resolved_text_ids.insert(id.to_owned());
            rust_texts.push(text.clone());
        }
    }
    if resolved_text_ids != referenced_text_ids {
        return Err("rust-entry-material-ref-unresolved");
    }

    let rust_gaps: Vec<serde_json::Value> = all_gaps
        .iter()
        .filter(|gap| {
            matches!(
                gap.get("ecosystem").and_then(serde_json::Value::as_str),
                Some("cargo" | "platform")
            )
        })
        .cloned()
        .collect();

    let reconstructed = serde_json::json!({
        "schemaVersion": 1,
        "target": target.clone(),
        "provenance": cargo_provenance.clone(),
        "entries": rust_entries,
        "texts": rust_texts,
        "gaps": rust_gaps,
    });

    let preserved_bytes =
        serde_json::to_vec(&reconstructed).map_err(|_| "rust-inventory-serialize-failed")?;
    if sha256_hex(&preserved_bytes) != expected_native_cargo_sha256 {
        return Err("rust-inventory-native-digest-mismatch");
    }

    let mut canonical_bytes = Vec::with_capacity(preserved_bytes.len());
    write_canonical_json(&reconstructed, &mut canonical_bytes)?;
    if sha256_hex(&canonical_bytes) != expected_build_sha256 {
        return Err("rust-inventory-build-digest-mismatch");
    }

    Ok(reconstructed)
}

#[cfg(test)]
mod tests {
    use super::{derive_rust_snapshot_from_native, sha256_hex, write_canonical_json};
    use serde_json::json;

    fn sample_pair() -> (serde_json::Value, serde_json::Value, String) {
        let cargo_text = "MIT License\nCopyright Test\n";
        let cargo_hash = sha256_hex(cargo_text.as_bytes());
        let cargo_text_id = format!("sha256-{cargo_hash}");

        let std_text = "Apache-2.0 WITH LLVM-exception\n";
        let std_hash = sha256_hex(std_text.as_bytes());
        let std_text_id = format!("sha256-{std_hash}");

        let maven_text = "Apache 2.0 AndroidX\n";
        let maven_hash = sha256_hex(maven_text.as_bytes());
        let maven_text_id = format!("sha256-{maven_hash}");

        let target = json!({
            "platform": "android",
            "triple": "aarch64-linux-android",
            "profile": "debug",
            "features": ["tool-dns", "tool-node-probe", "tool-route"]
        });
        let cargo_prov = json!({
            "kind": "cargo-target-resolve",
            "inputs": [{"label": "src-tauri/Cargo.lock", "sha256": "a".repeat(64)}]
        });
        let cargo_entry = json!({
            "id": "cargo:example@1.0.0:111111111111",
            "ecosystem": "cargo",
            "name": "example",
            "version": "1.0.0",
            "declaredLicense": "MIT",
            "source": "registry+https://github.com/rust-lang/crates.io-index",
            "evidence": [{"kind": "resolved-target", "detail": "Resolved"}],
            "licenseTextIds": [cargo_text_id],
            "noticeTextIds": [],
            "textStatus": "available",
            "missing": []
        });
        let std_entry = json!({
            "id": "platform:Rust standard library@rustc 1.100.1:222222222222",
            "ecosystem": "platform",
            "name": "Rust standard library",
            "version": "rustc 1.100.1",
            "declaredLicense": null,
            "source": "rust-toolchain:selected-target",
            "evidence": [{"kind": "build-input", "detail": "Sysroot"}],
            "licenseTextIds": [std_text_id],
            "noticeTextIds": [],
            "textStatus": "available",
            "missing": []
        });
        let maven_entry = json!({
            "id": "maven:androidx.core:core@1.0.0:333333333333",
            "ecosystem": "maven",
            "name": "androidx.core:core",
            "version": "1.0.0",
            "declaredLicense": "Apache-2.0",
            "source": "maven-central",
            "evidence": [{"kind": "resolved-runtime", "detail": "Gradle"}],
            "licenseTextIds": [maven_text_id],
            "noticeTextIds": [],
            "textStatus": "available",
            "missing": []
        });
        let cargo_gap = json!({
            "ecosystem": "cargo",
            "id": "cargo:example@1.0.0:111111111111",
            "reason": "package-specific-legal-material-not-provided"
        });
        let npm_gap = json!({
            "ecosystem": "npm",
            "id": "npm:svelte-toolbelt@0.10.6:444444444444",
            "reason": "license-declaration-not-provided"
        });
        let cargo_text_obj = json!({
            "id": cargo_text_id,
            "sha256": cargo_hash,
            "name": "LICENSE",
            "kind": "license",
            "source": "example/LICENSE",
            "text": cargo_text
        });
        let std_text_obj = json!({
            "id": std_text_id,
            "sha256": std_hash,
            "name": "Apache-2.0.txt",
            "kind": "license",
            "source": "rust-toolchain-license-terms/Apache-2.0.txt",
            "text": std_text
        });
        let maven_text_obj = json!({
            "id": maven_text_id,
            "sha256": maven_hash,
            "name": "LICENSE.txt",
            "kind": "license",
            "source": "androidx/LICENSE.txt",
            "text": maven_text
        });

        let rust_inventory = json!({
            "schemaVersion": 1,
            "target": target,
            "provenance": cargo_prov,
            "entries": [cargo_entry, std_entry],
            "texts": [cargo_text_obj, std_text_obj],
            "gaps": [cargo_gap]
        });
        let cargo_sha = sha256_hex(&serde_json::to_vec(&rust_inventory).unwrap());
        let mut canonical = Vec::new();
        write_canonical_json(&rust_inventory, &mut canonical).unwrap();
        let build_sha = sha256_hex(&canonical);

        let native_inventory = json!({
            "schemaVersion": 1,
            "target": rust_inventory["target"],
            "provenance": {
                "kind": "android-packaged-license-inventory",
                "inventories": [
                    {"kind": "gradle-resolved-debug-runtime"},
                    rust_inventory["provenance"],
                    {"kind": "vite-client-build"}
                ],
                "inputs": [
                    {"label": "gradle-inventory", "sha256": "b".repeat(64)},
                    {"label": "cargo-inventory", "sha256": cargo_sha},
                    {"label": "frontend-inventory", "sha256": "c".repeat(64)}
                ]
            },
            "entries": [
                rust_inventory["entries"][0],
                maven_entry,
                rust_inventory["entries"][1]
            ],
            "texts": [
                rust_inventory["texts"][0],
                maven_text_obj,
                rust_inventory["texts"][1]
            ],
            "gaps": [
                rust_inventory["gaps"][0],
                npm_gap
            ]
        });

        (rust_inventory, native_inventory, build_sha)
    }

    #[test]
    fn derived_android_rust_inventory_matches_original_fields_counts_and_hashes_exactly() {
        let (expected_rust, native, build_sha) = sample_pair();
        let derived = derive_rust_snapshot_from_native(&native, &build_sha).unwrap();
        assert_eq!(derived, expected_rust);
        assert_eq!(
            serde_json::to_vec(&derived).unwrap(),
            serde_json::to_vec(&expected_rust).unwrap()
        );
        assert_eq!(derived["entries"].as_array().unwrap().len(), 2);
        assert_eq!(derived["texts"].as_array().unwrap().len(), 2);
        assert_eq!(derived["gaps"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn derived_android_rust_inventory_fails_closed_on_drift_or_missing_entry() {
        let (_expected_rust, native, build_sha) = sample_pair();

        // Wrong build-time digest must fail closed.
        assert_eq!(
            derive_rust_snapshot_from_native(&native, &"0".repeat(64)).unwrap_err(),
            "rust-inventory-build-digest-mismatch"
        );

        // Dropping an entry from native must fail closed instead of returning a partial list.
        let mut truncated = native.clone();
        truncated["entries"].as_array_mut().unwrap().remove(0);
        assert_eq!(
            derive_rust_snapshot_from_native(&truncated, &build_sha).unwrap_err(),
            "rust-inventory-native-digest-mismatch"
        );

        // Tampering with text body must fail closed on text digest check.
        let mut tampered_text = native.clone();
        tampered_text["texts"][0]["text"] = json!("Tampered text");
        assert_eq!(
            derive_rust_snapshot_from_native(&tampered_text, &build_sha).unwrap_err(),
            "rust-text-digest-mismatch"
        );

        // Missing cargo provenance must fail closed.
        let mut missing_prov = native.clone();
        missing_prov["provenance"]["inventories"] = json!([{"kind": "vite-client-build"}]);
        assert_eq!(
            derive_rust_snapshot_from_native(&missing_prov, &build_sha).unwrap_err(),
            "native-inventory-cargo-provenance-missing"
        );
    }

    #[test]
    fn derived_android_rust_inventory_rejects_empty_or_malformed_build_digest() {
        let (_, native, build_sha) = sample_pair();
        for malformed in [
            String::new(),
            "0".repeat(63),
            "0".repeat(65),
            "A".repeat(64),
            "g".repeat(64),
            format!("{build_sha}\n"),
        ] {
            assert_eq!(
                derive_rust_snapshot_from_native(&native, &malformed).unwrap_err(),
                "rust-inventory-build-digest-invalid"
            );
        }
    }
}
