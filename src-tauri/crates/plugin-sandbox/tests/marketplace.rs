use base64::Engine;
use serde_json::{json, Value};
use std::{cell::RefCell, collections::BTreeMap, io::Cursor};
use zip::ZipArchive;
use znet_plugin_sandbox::{
    contract::{sha256, Target},
    distribution::{
        directory::Directory,
        package,
        remote::{Remote, MARKETPLACE_API_URL},
        store::Store,
    },
};

#[path = "support/distribution.rs"]
mod support;
use support::*;

fn snapshot(version: &str, channel: &str, bytes: &[u8]) -> Value {
    let reg = registration();
    let signature = if bytes.starts_with(b"PK\x03\x04") {
        let mut zip = ZipArchive::new(Cursor::new(bytes)).unwrap();
        let envelope: Value =
            serde_json::from_reader(zip.by_name("META-INF/signature.json").unwrap()).unwrap();
        envelope["signature"].as_str().unwrap().to_owned()
    } else {
        serde_json::from_slice::<package::Envelope>(bytes)
            .unwrap()
            .signature
    };
    json!({
        "schema_version": 1,
        "snapshot_version": format!("sha256:{}", "a".repeat(64)),
        "sources": {"registry_schema": 3, "stale_products": []},
        "products": [{
            "id": "example.product",
            "repository": reg.repository,
            "publisher": reg.publisher,
            "name": reg.name,
            "description": reg.description,
            "license": reg.license,
            "maintainers": reg.maintainers,
            "release_source": reg.release_source,
            "targets": [{
                "host": "znet-sink",
                "package_id": reg.id,
                "surfaces": reg.surfaces,
                "capabilities": reg.capabilities,
                "releases": [{
                    "version": version,
                    "channel": channel,
                    "published_at": "2026-09-15T00:00:00Z",
                    "notes_url": format!("https://github.com/example/plugin/releases/tag/v{version}"),
                    "host_version": {"min": "0.0.1", "max_exclusive": "0.1.0"},
                    "surfaces": [],
                    "capabilities": ["plugin.self.read"],
                    "artifacts": [{
                        "os": "any",
                        "arch": "any",
                        "url": format!("https://github.com/example/plugin/releases/download/v{version}/plugin.zspkg"),
                        "size": bytes.len(),
                        "sha256": sha256(bytes),
                        "signature": {"algorithm": "ed25519", "value": signature}
                    }]
                }]
            }]
        }]
    })
}

fn signed_application(version: &str) -> Vec<u8> {
    let payload = payload(version, json!("any"));
    let component = &payload.components[0];
    let manifest = package::ApplicationManifest {
        schema_version: 1,
        host: payload.host.clone(),
        plugin_id: payload.plugin_id.clone(),
        version: payload.version.clone(),
        components: vec![package::ApplicationComponent {
            id: component.manifest.component_id.clone(),
            manifest: "components/identity/manifest.json".into(),
            entry: "components/identity/index.js".into(),
        }],
        pages: Vec::new(),
        widgets: Vec::new(),
        files: BTreeMap::new(),
    };
    let files = BTreeMap::from([
        (
            "components/identity/manifest.json".into(),
            serde_json::to_vec(&component.manifest).unwrap(),
        ),
        (
            "components/identity/index.js".into(),
            component.source.as_bytes().to_vec(),
        ),
    ]);
    package::sign_application_with_registration(manifest, files, &SEED, registration()).unwrap()
}

#[test]
fn online_upgrade_from_json_to_zip_preserves_rollback() {
    let root = tempfile::tempdir().unwrap();
    let store = Store::new(root.path()).unwrap();
    let target = Target::native_desktop().unwrap();
    let old = signed(&payload("1.0.0", json!("any")));
    store
        .install(&old, &registration(), &target, "0.0.1")
        .unwrap();
    let bytes = signed_application("1.1.0");
    let directory = directory(&snapshot("1.1.0", "stable", &bytes), "0.0.1");
    let registration = &directory.plugins[0];
    let remote = Remote::new()
        .unwrap()
        .with_package_fetch(|_, _, _| Ok(bytes.clone()));
    let release = remote.release(registration, "v1.1.0").unwrap();
    let downloaded = remote.download(registration, &release).unwrap();
    store
        .install(&downloaded, registration, &target, "0.0.1")
        .unwrap();
    assert_eq!(store.current(registration).unwrap().version, "1.1.0");
    assert_eq!(
        store
            .rollback(registration, &target, "0.0.1")
            .unwrap()
            .version,
        "1.0.0"
    );
}

fn directory(value: &Value, host_version: &str) -> Directory {
    Directory::parse_marketplace(&serde_json::to_vec(value).unwrap(), host_version).unwrap()
}

#[test]
fn marketplace_metadata_selects_the_release_and_only_github_supplies_package_bytes() {
    let bytes = signed(&payload("1.0.0", json!("any")));
    let value = snapshot("1.0.0", "stable", &bytes);
    let directory = directory(&value, "0.0.1");
    let registration = &directory.plugins[0];
    assert_eq!(registration.product_id.as_deref(), Some("example.product"));
    assert_eq!(registration.releases.len(), 1);

    let seen = RefCell::new(Vec::new());
    let remote = Remote::with_fetch(|url, _| {
        panic!("release discovery must not query the publisher: {url}")
    })
    .unwrap()
    .with_package_fetch(|url, limit, expected_sha256| {
        seen.borrow_mut()
            .push((url.to_owned(), limit, expected_sha256.to_owned()));
        Ok(bytes.clone())
    });
    let releases = remote.releases(registration).unwrap();
    assert_eq!(releases.len(), 1);
    assert_eq!(releases[0].tag_name, "v1.0.0");
    let selected = remote.release(registration, "v1.0.0").unwrap();
    assert_eq!(remote.download(registration, &selected).unwrap(), bytes);
    let seen = seen.borrow();
    assert_eq!(seen.len(), 1);
    assert_eq!(
        seen[0].0,
        "https://github.com/example/plugin/releases/download/v1.0.0/plugin.zspkg"
    );
    assert_eq!(seen[0].1, bytes.len());
    assert_eq!(seen[0].2, sha256(&bytes));
}

#[test]
fn current_marketplace_endpoint_is_metadata_only_and_future_domain_is_not_required() {
    assert_eq!(
        MARKETPLACE_API_URL,
        "https://zerodenet.github.io/plugins/api/plugins.json"
    );
    let remote = Remote::with_fetch(|url, _| {
        if url.ends_with("/catalogs/znet-sink.json") {
            return Err("catalog unavailable".into());
        }
        assert_eq!(url, MARKETPLACE_API_URL);
        Ok(serde_json::to_vec(&snapshot(
            "1.0.0",
            "stable",
            &signed(&payload("1.0.0", json!("any"))),
        ))
        .unwrap())
    })
    .unwrap()
    .for_host("0.0.1")
    .unwrap();
    assert_eq!(remote.directory().unwrap().plugins.len(), 1);
}

#[test]
fn incompatible_and_foreign_release_metadata_is_rejected_before_download() {
    let bytes = signed(&payload("1.0.0", json!("any")));
    let original = snapshot("1.0.0", "stable", &bytes);
    let mut incompatible = original.clone();
    incompatible["products"][0]["targets"][0]["releases"][0]["host_version"]["min"] =
        json!("1.0.0");
    incompatible["products"][0]["targets"][0]["releases"][0]["host_version"]
        .as_object_mut()
        .unwrap()
        .remove("max_exclusive");
    assert!(directory(&incompatible, "0.0.1").plugins[0]
        .releases
        .is_empty());

    for (pointer, replacement) in [
        ("/products/0/targets/0/releases/0/channel", json!("nightly")),
        (
            "/products/0/targets/0/releases/0/artifacts/0/url",
            json!("https://github.com/other/plugin/releases/download/v1.0.0/plugin.zspkg"),
        ),
        (
            "/products/0/targets/0/releases/0/artifacts/0/url",
            json!("https://plugins.zerodenet.org/download/plugin.zspkg"),
        ),
        (
            "/products/0/targets/0/releases/0/artifacts/0/signature/algorithm",
            json!("none"),
        ),
    ] {
        let mut bad = original.clone();
        *bad.pointer_mut(pointer).unwrap() = replacement;
        assert!(
            Directory::parse_marketplace(&serde_json::to_vec(&bad).unwrap(), "0.0.1").is_err(),
            "accepted {pointer}"
        );
    }
}

#[test]
fn release_discovery_excludes_packages_for_another_platform() {
    let bytes = signed(&payload("1.0.0", json!("any")));
    let mut value = snapshot("1.0.0", "stable", &bytes);
    let foreign_os = if cfg!(target_os = "windows") {
        "darwin"
    } else {
        "windows"
    };
    let artifact = &mut value["products"][0]["targets"][0]["releases"][0]["artifacts"][0];
    artifact["os"] = json!(foreign_os);
    artifact["arch"] = json!("amd64");
    let directory = directory(&value, "0.0.1");
    let remote = Remote::new().unwrap();
    assert!(remote.releases(&directory.plugins[0]).unwrap().is_empty());
    assert!(remote.release(&directory.plugins[0], "v1.0.0").is_err());
}

#[test]
fn marketplace_ranges_treat_prerelease_clients_as_their_base_release() {
    let bytes = signed(&payload("1.0.0", json!("any")));
    let value = snapshot("1.0.0", "stable", &bytes);
    assert_eq!(
        directory(&value, "0.0.2-dev.202609151725").plugins[0]
            .releases
            .len(),
        1
    );
    assert!(directory(&value, "0.1.0-dev.202609151725").plugins[0]
        .releases
        .is_empty());
}

#[test]
fn package_size_digest_signature_and_identity_must_match_the_marketplace() {
    for bytes in [
        signed(&payload("1.0.0", json!("any"))),
        signed_application("1.0.0"),
    ] {
        for fault in ["size", "digest", "signature", "version"] {
            let mut value = snapshot("1.0.0", "stable", &bytes);
            let artifact = &mut value["products"][0]["targets"][0]["releases"][0]["artifacts"][0];
            match fault {
                "size" => artifact["size"] = json!(bytes.len() + 1),
                "digest" => artifact["sha256"] = json!("0".repeat(64)),
                "signature" => {
                    artifact["signature"]["value"] =
                        json!(base64::engine::general_purpose::STANDARD.encode([0_u8; 64]))
                }
                "version" => {
                    value["products"][0]["targets"][0]["releases"][0]["version"] = json!("1.0.1")
                }
                _ => unreachable!(),
            }
            let Ok(directory) =
                Directory::parse_marketplace(&serde_json::to_vec(&value).unwrap(), "0.0.1")
            else {
                continue;
            };
            let registration = &directory.plugins[0];
            let remote = Remote::new()
                .unwrap()
                .with_package_fetch(|_, _, _| Ok(bytes.clone()));
            let release = remote.releases(registration).unwrap().remove(0);
            assert!(
                remote.download(registration, &release).is_err(),
                "accepted {fault}"
            );
        }
    }
}

#[test]
fn verified_install_upgrade_preserves_store_and_rollback() {
    let root = tempfile::tempdir().unwrap();
    let store = Store::new(root.path()).unwrap();
    let mut registration = registration();
    for version in ["1.0.0", "1.1.0"] {
        let bytes = signed(&payload(version, json!("any")));
        registration.releases = directory(&snapshot(version, "stable", &bytes), "0.0.1")
            .plugins
            .remove(0)
            .releases;
        store
            .install(
                &bytes,
                &registration,
                &Target::native_desktop().unwrap(),
                "0.0.1",
            )
            .unwrap();
    }
    assert_eq!(store.current(&registration).unwrap().version, "1.1.0");
    assert_eq!(
        store
            .rollback(&registration, &Target::native_desktop().unwrap(), "0.0.1")
            .unwrap()
            .version,
        "1.0.0"
    );
}

#[test]
fn directory_resolves_only_compatible_publisher_targets_and_rechecks_before_download() {
    let bytes = signed(&payload("1.0.0", json!("any")));
    let mut registration = registration();
    registration.product_id = Some("example.product".into());
    registration.capabilities.clear();
    let id = registration.id.clone();
    let catalog = json!({"schema_version":2,"host":"znet-sink","plugins":[registration]});
    let invalid = std::cell::Cell::new(false);
    let remote=Remote::with_fetch(|url,_|{
 if url==znet_plugin_sandbox::distribution::remote::DIRECTORY_URL{return Ok(serde_json::to_vec(&catalog)?)}
 let repo="https://github.com/example/plugin";
 let versions=["2.0.0","1.9.0","1.8.0","1.7.0","1.6.0","1.5.0","1.0.0"];
 if url=="https://api.github.com/repos/example/plugin/releases?per_page=100"{
 let list=versions.map(|v|json!({"tag_name":format!("v{v}"),"html_url":format!("{repo}/releases/tag/v{v}"),"draft":false,"prerelease":false,"assets":[{"name":"marketplace-entry.json","size":1250,"browser_download_url":format!("{repo}/releases/download/v{v}/marketplace-entry.json")}]}));
 return Ok(serde_json::to_vec(&list)?)
 }
 let version=versions.into_iter().find(|v|url==format!("{repo}/releases/download/v{v}/marketplace-entry.json")).expect("unexpected source");
 let snapshot=snapshot(version,"stable",&bytes);
 let product=&snapshot["products"][0];
 let mut target=product["targets"][0]["releases"][0].clone();
 target["host"]=json!("znet-sink");
 target["package_id"]=json!(id);
 match version{
 "2.0.0"=>target["requires_methods"]=json!(["future_host_method"]),
 "1.9.0"=>target["api_version"]=json!(2),
 "1.8.0"=>target["host_version"]["min"]=json!("0.0.9"),
 "1.7.0"=>target["host"]=json!("zboard"),
 "1.6.0"=>target["package_id"]=json!("other.plugin"),
 "1.5.0"=>target["capabilities"]=json!(["unknown.capability"]),
 _=>{}
 }
 let doc=json!({"schema_version":1,"repository":repo,"publisher":product["publisher"],
 "product_id":if invalid.get(){"changed.product"}else{"example.product"},
 "source":{"tag":format!("v{version}"),"commit":"a".repeat(40)},
 "release":{"version":version,"channel":"stable","notes_url":target["notes_url"],"published_at":target["published_at"],"targets":[target]}});
 Ok(serde_json::to_vec(&doc)?)
 }).unwrap().for_host("0.0.3-dev.1").unwrap().with_package_fetch(|_,_,_|Ok(bytes.clone()));
    let mut catalog = remote.directory().unwrap();
    remote.resolve(&mut catalog, &id, None).unwrap();
    let reg = catalog.find(&id).unwrap();
    let releases = remote.releases(reg).unwrap();
    assert_eq!(releases.len(), 1);
    assert_eq!(releases[0].tag_name, "v1.0.0");
    assert!(reg.capabilities.is_empty());
    assert!(remote.resolve(&mut catalog, &id, Some("v2.0.0")).is_err());
    remote.resolve(&mut catalog, &id, Some("v1.0.0")).unwrap();
    assert_eq!(
        remote
            .download(catalog.find(&id).unwrap(), &releases[0])
            .unwrap(),
        bytes
    );
    let mut refreshed = remote.directory().unwrap();
    refreshed.retain_package_boundaries(&catalog);
    assert!(package::verify(&bytes, refreshed.find(&id).unwrap()).is_ok());
    let mut rotated = remote.directory().unwrap();
    rotated.plugins[0].publisher.public_key =
        base64::engine::general_purpose::STANDARD.encode([7; 32]);
    rotated.retain_package_boundaries(&catalog);
    assert!(rotated.plugins[0].capabilities.is_empty());
    invalid.set(true);
    assert!(remote.resolve(&mut catalog, &id, Some("v1.0.0")).is_err());
}

#[test]
fn cached_snapshot_also_filters_missing_host_methods() {
    let bytes = signed(&payload("1.0.0", json!("any")));
    let mut doc = snapshot("1.0.0", "stable", &bytes);
    doc["products"][0]["targets"][0]["releases"][0]["requires_methods"] =
        json!(["future_host_method"]);
    assert!(directory(&doc, "0.0.3").plugins[0].releases.is_empty());
}

#[test]
fn standalone_inspection_restores_only_signed_permissions_for_the_same_key() {
    let root = tempfile::tempdir().unwrap();
    let store = Store::new(root.path()).unwrap();
    let mut reg = registration();
    let bytes = signed(&payload("1.0.0", json!("any")));
    store
        .install(&bytes, &reg, &Target::native_desktop().unwrap(), "0.0.1")
        .unwrap();
    reg.capabilities.clear();
    assert!(store.current(&reg).is_err());
    store.include_installed_declarations(&mut reg).unwrap();
    assert_eq!(store.current(&reg).unwrap().version, "1.0.0");
    reg.publisher.public_key = base64::engine::general_purpose::STANDARD.encode([9; 32]);
    reg.capabilities.clear();
    assert!(store.include_installed_declarations(&mut reg).is_err());
    assert!(reg.capabilities.is_empty());
}
