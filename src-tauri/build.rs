mod build_license_inventory;

fn emit_build_identity() {
    println!("cargo:rerun-if-changed=../.git/HEAD");
    if let Ok(head) = std::fs::read_to_string("../.git/HEAD") {
        if let Some(reference) = head.trim().strip_prefix("ref: ") {
            println!("cargo:rerun-if-changed=../.git/{reference}");
        }
    }

    let git_commit = std::process::Command::new("git")
        .args(["rev-parse", "--short=12", "HEAD"])
        .output()
        .ok()
        .filter(|out| out.status.success())
        .and_then(|out| String::from_utf8(out.stdout).ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "unknown".to_string());

    let git_dirty = std::process::Command::new("git")
        .args(["status", "--porcelain", "--untracked-files=no"])
        .output()
        .ok()
        .filter(|out| out.status.success())
        .map(|out| !out.stdout.is_empty())
        .unwrap_or(false);

    let build_time_utc = format_utc_now();
    let profile = std::env::var("PROFILE").unwrap_or_else(|_| "unknown".to_string());
    let target = std::env::var("TARGET").unwrap_or_else(|_| "unknown".to_string());

    println!("cargo:rustc-env=ZNET_GIT_COMMIT={git_commit}");
    println!("cargo:rustc-env=ZNET_GIT_DIRTY={git_dirty}");
    println!("cargo:rustc-env=ZNET_BUILD_TIME_UTC={build_time_utc}");
    println!("cargo:rustc-env=ZNET_BUILD_PROFILE={profile}");
    println!("cargo:rustc-env=ZNET_TARGET_TRIPLE={target}");
}

fn format_utc_now() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    // Civil date from Unix days (Howard Hinnant algorithm).
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let hour = rem / 3600;
    let min = (rem % 3600) / 60;
    let sec = rem % 60;
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + i64::from(m <= 2);
    format!("{year:04}-{m:02}-{d:02}T{hour:02}:{min:02}:{sec:02}Z")
}

fn main() {
    emit_build_identity();
    println!("cargo:rerun-if-env-changed=ZNET_PRODUCT");
    println!("cargo:rerun-if-changed=../products/desktop.json");
    let features = [
        ("tool-dns", "CARGO_FEATURE_TOOL_DNS"),
        ("tool-route", "CARGO_FEATURE_TOOL_ROUTE"),
        ("tool-node-probe", "CARGO_FEATURE_TOOL_NODE_PROBE"),
    ];
    let selected: Vec<&str> = features
        .iter()
        .filter(|(_, env)| std::env::var_os(env).is_some())
        .map(|(name, _)| *name)
        .collect();
    if let Ok(product) = std::env::var("ZNET_PRODUCT") {
        let products: serde_json::Value = serde_json::from_str(
            &std::fs::read_to_string("../products/desktop.json").expect("product catalog"),
        )
        .expect("valid product catalog");
        let expected: Vec<&str> = products[&product]
            .as_array()
            .expect("unknown ZNET_PRODUCT")
            .iter()
            .map(|value| value.as_str().expect("feature name"))
            .collect();
        assert_eq!(
            selected, expected,
            "frontend/backend product selection mismatch; use pnpm product"
        );
    }
    // Release binaries embed frontend assets. Reject stale or differently selected assets.
    if std::env::var("PROFILE").as_deref() == Ok("release") {
        println!("cargo:rerun-if-changed=../build/product-composition.json");
        let assets: serde_json::Value = serde_json::from_str(
            &std::fs::read_to_string("../build/product-composition.json")
                .expect("build frontend product before release binary"),
        )
        .expect("valid frontend product manifest");
        let expected: Vec<&str> = assets["features"]
            .as_array()
            .expect("frontend feature list")
            .iter()
            .map(|value| value.as_str().expect("feature name"))
            .collect();
        assert_eq!(
            selected, expected,
            "embedded frontend/backend features differ"
        );
    }
    build_license_inventory::emit(&selected);
    tauri_build::build()
}
