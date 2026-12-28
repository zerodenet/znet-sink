use super::*;
use base64::{engine::general_purpose::STANDARD, Engine};
use std::sync::{Arc, Mutex};
use std::time::Instant;
use znet_plugin_sandbox::{
    contract::{sha256, Limits, Manifest},
    distribution::{
        directory::Registration,
        package::{self, Payload, SourceComponent},
    },
};

#[derive(serde::Deserialize)]
struct ExternalPluginBootstrap {
    configuration: BTreeMap<String, String>,
    state: BTreeMap<String, String>,
    vault_base64: BTreeMap<String, String>,
    scheduled_action: String,
    expected: serde_json::Value,
}

struct ExternalManagedAcceptanceStore {
    state: crate::state::app_state::AppState,
    apply_count: usize,
    metadata_update_count: usize,
    sync_complete_count: usize,
    managed_subscription_id: Option<String>,
}

impl ExternalManagedAcceptanceStore {
    fn new(dir: std::path::PathBuf) -> Self {
        let state = crate::state::app_state::AppState::open_in_dir(&dir)
            .expect("open isolated v2 acceptance store");
        Self {
            state,
            apply_count: 0,
            metadata_update_count: 0,
            sync_complete_count: 0,
            managed_subscription_id: None,
        }
    }

    fn seed_manual_collision(
        &mut self,
        input: &crate::models::proxy_config::ManagedConfigApplyInput,
    ) {
        if !self.state.get_proxy_configs().unwrap().is_empty() {
            return;
        }
        let mut manual = crate::models::proxy_config::ProxyConfig {
            id: "manual-config".into(),
            name: format!(
                "{} / {}",
                input.source_name.as_deref().unwrap_or("source"),
                input.name
            ),
            position: 0,
            content: Some(serde_json::json!({"outbounds": []})),
            subscription: Some(crate::models::proxy_config::SubscriptionOptions {
                url: input.url.clone(),
                enabled: true,
                update_interval_secs: 0,
                format: crate::models::proxy_config::SubscriptionFormat::parse(Some(&input.format)),
                user_agent: None,
                etag: None,
                last_modified: None,
                content_sha256: None,
                last_updated_at_unix_ms: None,
                last_checked_at_unix_ms: None,
                last_error: None,
                last_error_phase: None,
                last_error_rolled_back: None,
                last_error_local_rolled_back: None,
                last_error_runtime_rollback_status: None,
                last_error_retryable: None,
                node_count: None,
                upload_bytes: None,
                download_bytes: None,
                used_bytes: None,
                total_bytes: None,
                expire_at_unix_ms: None,
            }),
            selections: Default::default(),
            rule_sets: Vec::new(),
            endpoint_preferences: Default::default(),
            dns_preference: Default::default(),
            proxy_mode: None,
            content_redacted: None,
            managed_source: None,
            revision: 1,
            created_at_unix_ms: 1,
            updated_at_unix_ms: 1,
            capabilities: Default::default(),
        };
        self.state
            .db()
            .upsert_proxy_config(&mut manual, None, true)
            .unwrap();
        self.state.sync_memory_from_db().unwrap();
    }
}
const SEED: [u8; 32] = [17; 32];

#[test]
fn signed_page_resources_render_without_filesystem_or_network_urls() {
    let page = VerifiedPage {
        id: "manage".into(),
        title: "Manage".into(),
        kind: package::PageKind::Management,
        html: "<!doctype html><html><head></head><body><main>Manage</main></body></html>".into(),
        styles: vec!["main { color: red; }".into()],
        scripts: vec!["globalThis.ready = true;".into()],
    };
    let rendered = render_page(&page);
    assert!(rendered.contains(&format!(
        "data:text/css;base64,{}",
        STANDARD.encode(&page.styles[0])
    )));
    assert!(rendered.contains(&format!(
        "data:text/javascript;base64,{}",
        STANDARD.encode(&page.scripts[0])
    )));
    assert!(rendered.find("data:text/css").unwrap() < rendered.find("</head>").unwrap());
    assert!(rendered.find("data:text/javascript").unwrap() < rendered.find("</body>").unwrap());
    assert!(!rendered.contains("file://"));
    assert!(!rendered.contains("http://"));
}
// Fixtures exercise the real Host, which checks the compiled client version.
const HOST_VERSION: &str = env!("CARGO_PKG_VERSION");
fn registration() -> Registration {
    serde_json::from_value(serde_json::json!({"id":"org.example.plugin","repository":"https://github.com/example/plugin","publisher":{"id":"example","public_key":STANDARD.encode(ed25519_dalek::SigningKey::from_bytes(&SEED).verifying_key().to_bytes())},"name":"Example","description":"Test","license":"MIT","maintainers":["example"],"release_source":{"type":"github-releases","metadata_asset":"marketplace-entry.json"},"surfaces":[],"capabilities":["plugin.self.read","network.get","network.request","network.configured.request","records.summary.read","subscriptions.manage","tasks.schedule","plugin.storage.read","plugin.storage.write","crypto.device.use","browser.callback","secrets.persistent.read","secrets.persistent.write"]})).unwrap()
}
pub(super) fn setup(unsupported: bool) -> (tempfile::TempDir, Host, Manager) {
    let source = "JSON.parse(hostCall('{\"capability\":\"plugin.self.read\",\"scope\":\"self\"}'))";
    let request = if unsupported {
        serde_json::json!({"capability":"records.summary.read","scope":"selection:test"})
    } else {
        serde_json::json!({"capability":"plugin.self.read","scope":"self"})
    };
    setup_component(source, request)
}
pub(super) fn setup_component(
    source: &str,
    request: serde_json::Value,
) -> (tempfile::TempDir, Host, Manager) {
    setup_component_with_configuration(source, request, serde_json::Value::Null)
}
fn setup_component_with_configuration(
    source: &str,
    request: serde_json::Value,
    configuration: serde_json::Value,
) -> (tempfile::TempDir, Host, Manager) {
    let root = tempfile::tempdir().unwrap();
    let host = Host {
        root: Some(root.path().into()),
        ..Host::default()
    };
    let manager = Manager::default();
    let required = if request.is_array() {
        request
    } else {
        serde_json::json!([request])
    };
    let manifest: Manifest = serde_json::from_value(serde_json::json!({"schema_version":1,"host":"znet-sink","plugin_id":"org.example.plugin","component_id":"identity","version":"1.0.0","requires_host":format!("={HOST_VERSION}"),"api_version":1,"runtime":"javascript-v1","minimum_isolation":"vm","targets":"any","required":required,"optional":[],"configuration":configuration,"source_sha256":sha256(source.as_bytes()),"limits":Limits::default()})).unwrap();
    let payload = Payload {
        schema_version: 1,
        host: "znet-sink".into(),
        plugin_id: "org.example.plugin".into(),
        version: "1.0.0".into(),
        components: vec![SourceComponent {
            manifest,
            source: source.into(),
        }],
        pages: Vec::new(),
        widgets: Vec::new(),
    };
    let bytes = package::sign(&serde_json::to_vec(&payload).unwrap(), &SEED).unwrap();
    let directory = Directory {
        snapshot_version: None,
        schema_version: 2,
        host: "znet-sink".into(),
        plugins: vec![registration()],
    };
    host.store()
        .unwrap()
        .install(
            &bytes,
            &directory.plugins[0],
            &Target::native_desktop().unwrap(),
            HOST_VERSION,
        )
        .unwrap();
    local_state::save_directory(root.path(), &directory).unwrap();
    host.state.lock().unwrap().directory = Some(directory);
    host.rescan(&manager, &host.store().unwrap()).unwrap();
    (root, host, manager)
}

#[test]
fn declarative_configuration_is_validated_persisted_and_passed_to_the_guest() {
    let source = "pluginInput.configuration";
    let schema = serde_json::json!({
        "title":"Provider source",
        "description":"Configure one compatible provider.",
        "fields":[
            {"id":"name","label":"Name","kind":"text","required":true},
            {"id":"origin","label":"Origin","kind":"https_origin","required":true},
            {"id":"path","label":"Path","kind":"select","required":true,"default":"direct","options":[{"value":"direct","label":"Direct"},{"value":"core","label":"Core"}]}
        ]
    });
    let (root, host, manager) = setup_component_with_configuration(
        source,
        serde_json::json!({"capability":"plugin.self.read","scope":"self"}),
        schema,
    );
    let before = host.snapshot(&manager);
    let row = &before.components[0];
    assert!(!row.configuration.as_ref().unwrap().configured);
    assert!(host
        .authorize(
            &manager,
            row.review.clone().unwrap(),
            row.permissions
                .iter()
                .map(|value| value.request.clone())
                .collect()
        )
        .is_err());
    assert!(host
        .configure(
            &manager,
            "org.example.plugin/identity",
            BTreeMap::from([("name".into(), "Example".into())])
        )
        .is_err());
    let values = BTreeMap::from([
        ("name".into(), "Example".into()),
        ("origin".into(), "https://panel.example.com".into()),
        ("path".into(), "direct".into()),
    ]);
    let configured = host
        .configure(&manager, "org.example.plugin/identity", values.clone())
        .unwrap();
    assert!(
        configured.components[0]
            .configuration
            .as_ref()
            .unwrap()
            .configured
    );
    assert_eq!(
        configuration::values(root.path(), "org.example.plugin/identity").unwrap(),
        values
    );
    let review = approve(&host, &manager);
    assert_eq!(
        host.run(&manager, review).unwrap()["origin"],
        "https://panel.example.com"
    );
}

#[test]
fn configured_https_origin_lists_only_authorize_declared_members() {
    let schema = serde_json::json!({
        "title":"Provider sources",
        "fields":[
            {"id":"origins","label":"Origins","kind":"https_origin_list","required":true}
        ]
    });
    let (_root, host, manager) = setup_component_with_configuration(
        "true",
        serde_json::json!({"capability":"network.configured.request","scope":"origins"}),
        schema,
    );
    assert!(host
        .configure(
            &manager,
            "org.example.plugin/identity",
            BTreeMap::from([(
                "origins".into(),
                serde_json::to_string(&["https://one.example.com", "https://two.example.com"])
                    .unwrap(),
            )]),
        )
        .is_ok());
    assert_eq!(
        host.configured_origin(
            "org.example.plugin",
            "identity",
            "origins",
            "https://two.example.com/connect",
        )
        .unwrap(),
        "https://two.example.com"
    );
    assert!(host
        .configured_origin(
            "org.example.plugin",
            "identity",
            "origins",
            "https://other.example.com/connect",
        )
        .is_err());
    assert!(host
        .configure(
            &manager,
            "org.example.plugin/identity",
            BTreeMap::from([(
                "origins".into(),
                "[\"https://one.example.com\",\"https://one.example.com\"]".into(),
            )]),
        )
        .is_err());
    assert!(host
        .configure(
            &manager,
            "org.example.plugin/identity",
            BTreeMap::from([("origins".into(), "[]".into())]),
        )
        .is_ok());
    assert!(host
        .configured_origin(
            "org.example.plugin",
            "identity",
            "origins",
            "https://one.example.com/connect",
        )
        .is_err());
}
fn approve(host: &Host, manager: &Manager) -> Review {
    let snapshot = host.snapshot(manager);
    let row = &snapshot.components[0];
    let review = row.review.clone().unwrap();
    assert!(
        host.run(manager, review.clone()).is_err(),
        "installation is not authorization"
    );
    let grants = row.permissions.iter().map(|p| p.request.clone()).collect();
    host.authorize(manager, review, grants).unwrap().components[0]
        .review
        .clone()
        .unwrap()
}

#[test]
fn reviewed_configuration_and_controls_reject_stale_consent_without_replacing_draft_values() {
    let (root, host, manager) = setup_component_with_configuration(
        "42",
        serde_json::json!({"capability":"plugin.self.read","scope":"self"}),
        serde_json::json!({"title":"Settings","fields":[{"id":"label","label":"Label","kind":"text","required":true}]}),
    );
    let original = host.snapshot(&manager).components[0]
        .review
        .clone()
        .unwrap();
    let values = BTreeMap::from([("label".into(), "confirmed".into())]);
    host.configure_reviewed(
        &manager,
        original.clone(),
        values.clone(),
        Arc::new(std::sync::atomic::AtomicBool::new(false)),
    )
    .unwrap();
    let enabled = approve(&host, &manager);
    assert!(host
        .configure_reviewed(
            &manager,
            original.clone(),
            BTreeMap::from([("label".into(), "old draft".into())]),
            Arc::new(std::sync::atomic::AtomicBool::new(false))
        )
        .is_err());
    assert_eq!(
        configuration::values(root.path(), &enabled.key).unwrap(),
        values
    );
    assert!(host.stop_reviewed(&manager, &original).is_err());
    assert!(host
        .revoke_permissions_reviewed(&manager, &original)
        .is_err());
    assert!(host.snapshot(&manager).components[0].enabled);
    host.stop_reviewed(&manager, &enabled).unwrap();
    let restarted = approve(&host, &manager);
    assert!(host.stop_reviewed(&manager, &enabled).is_err());
    assert!(host.snapshot(&manager).components[0].enabled);
    host.revoke_permissions_reviewed(&manager, &restarted)
        .unwrap();
    assert!(!host.snapshot(&manager).components[0].enabled);
}

/// Generic installed-package acceptance hook for an external publisher. It is
/// inert during the ordinary suite and exercises the same local-import path as
/// the desktop file picker when the two environment variables are provided.
#[test]
fn external_local_package_import_runs_in_vm_when_requested() {
    let Ok(package_path) = std::env::var("ZNET_EXTERNAL_PLUGIN_PACKAGE") else {
        return;
    };
    let plugin_id = std::env::var("ZNET_EXTERNAL_PLUGIN_ID")
        .expect("ZNET_EXTERNAL_PLUGIN_ID is required with ZNET_EXTERNAL_PLUGIN_PACKAGE");
    let bytes = std::fs::read(&package_path).expect("read external plugin package");
    let managed_acceptance = std::env::var_os("ZNET_EXTERNAL_PLUGIN_MANAGED_ACCEPTANCE").is_some();
    let mut bootstrap = std::env::var("ZNET_EXTERNAL_PLUGIN_BOOTSTRAP")
        .ok()
        .map(|path| {
            serde_json::from_slice::<ExternalPluginBootstrap>(
                &std::fs::read(path).expect("read external plugin bootstrap"),
            )
            .expect("decode external plugin bootstrap")
        });
    if managed_acceptance {
        let bootstrap = bootstrap
            .as_mut()
            .expect("managed subscription acceptance requires a bootstrap fixture");
        let binding = bootstrap
            .state
            .get_mut("source/source-1/subscription/binding")
            .expect("managed subscription acceptance binding");
        let mut value: serde_json::Value =
            serde_json::from_str(binding).expect("decode managed subscription binding");
        value["revision"] = serde_json::Value::Null;
        *binding = serde_json::to_string(&value).unwrap();
    }
    #[cfg(feature = "acceptance-test-utils")]
    if bootstrap.is_some() {
        let ca_path = std::env::var("ZNET_EXTERNAL_PLUGIN_CA")
            .expect("ZNET_EXTERNAL_PLUGIN_CA is required with a bootstrap fixture");
        znet_client_capabilities::network::install_acceptance_root_certificate(
            std::fs::read(ca_path).expect("read external plugin acceptance CA"),
        )
        .expect("install external plugin acceptance CA");
    }
    let root = tempfile::tempdir().unwrap();
    let host = std::sync::Arc::new(Host {
        root: Some(root.path().into()),
        ..Host::default()
    });
    let manager = std::sync::Arc::new(Manager::default());
    let managed_store = managed_acceptance.then(|| {
        Arc::new(Mutex::new(ExternalManagedAcceptanceStore::new(
            root.path().join("managed-subscription-store"),
        )))
    });

    let review = host
        .preview_local_bytes(&manager, &bytes, &plugin_id)
        .expect("preview signed local package");
    assert!(review.first_install);
    assert!(review.local_trust);
    assert!(review.requires_approval);
    assert!(host
        .install_local_bytes(&manager, &bytes, &plugin_id, None)
        .is_err());
    let mut installed = host
        .install_local_bytes(&manager, &bytes, &plugin_id, Some(&review.candidate_digest))
        .expect("install explicitly approved local package");
    if let Some(bootstrap) = &bootstrap {
        installed = host
            .configure(
                &manager,
                &format!("{plugin_id}/provider-source"),
                bootstrap.configuration.clone(),
            )
            .expect("configure external plugin acceptance source");
    }
    assert_eq!(installed.components.len(), 1);
    assert_eq!(installed.pages.len(), 1);
    assert_eq!(installed.pages[0].plugin_id, plugin_id);

    let component = &installed.components[0];
    assert_eq!(component.plugin_id, plugin_id);
    assert!(component
        .configuration
        .as_ref()
        .is_some_and(|value| value.configured));
    let review = component
        .review
        .clone()
        .expect("installed component review");
    assert!(host.run(&manager, review.clone()).is_err());
    let grants = component
        .permissions
        .iter()
        .map(|permission| permission.request.clone())
        .collect();
    let authorized = host
        .authorize(&manager, review, grants)
        .expect("authorize declared external plugin permissions");
    let review = authorized.components[0]
        .review
        .clone()
        .expect("authorized component review");
    let raw = host
        .run(&manager, review.clone())
        .expect("execute external plugin in QuickJS VM");
    assert_eq!(raw["znet_plugin_result"], 1);
    assert_eq!(raw["value"]["phase"], "needs-configuration");
    let status = host
        .invoke(
            &manager,
            None,
            &plugin_id,
            "provider-source",
            "status.get".into(),
            serde_json::Value::Null,
        )
        .expect("invoke installed external plugin");
    assert_eq!(status["phase"], "needs-configuration");

    if let Some(bootstrap) = bootstrap {
        for (key, value) in bootstrap.state {
            host.storage_put(
                &plugin_id,
                namespace::Area::State,
                key,
                STANDARD.encode(value.as_bytes()),
            )
            .expect("seed external plugin state");
        }
        for (key, value) in bootstrap.vault_base64 {
            let value = STANDARD
                .decode(value)
                .expect("decode external plugin vault fixture");
            host.vault_put(&plugin_id, &key, &value)
                .expect("seed external plugin vault");
        }
        let (component, authority, configuration, publisher, mut plugin_state) = {
            let state = host.state.lock().unwrap();
            let loaded = state.loaded.get(&review.key).unwrap();
            let mut configuration = loaded
                .component
                .manifest()
                .configuration
                .as_ref()
                .map_or_else(BTreeMap::new, |schema| schema.defaults());
            configuration.extend(loaded.configuration.clone());
            (
                loaded.component.clone(),
                loaded.authority.clone().unwrap(),
                configuration,
                loaded.publisher_fingerprint.clone(),
                namespace::runtime_state(root.path(), &loaded.publisher_fingerprint, &plugin_id)
                    .unwrap(),
            )
        };
        let dispatch_host = host.clone();
        let dispatch_manager = manager.clone();
        let dispatch_plugin = plugin_id.clone();
        let dispatch_managed_store = managed_store.clone();
        let dispatcher: znet_plugin_sandbox::runtime::HostSdkDispatcher = std::sync::Arc::new(
            move |lease, input| {
                let result = serde_json::from_str::<znet_plugin_sandbox::sdk::Call>(input)
                    .map_err(|_| znet_plugin_sandbox::contract::Error::InvalidOutput)
                    .and_then(|call| {
                        if call.method == znet_plugin_sandbox::sdk::Method::SubscriptionApply {
                            if let Some(store) = &dispatch_managed_store {
                                let (managed, _) = dispatch_host
                                    .managed_subscription_input_with_lease(
                                        &dispatch_plugin,
                                        lease,
                                        call,
                                    )
                                    .map_err(|_| {
                                        znet_plugin_sandbox::contract::Error::PermissionDenied
                                    })?;
                                let managed_debug = (
                                    managed.format.clone(),
                                    managed.content.chars().take(80).collect::<String>(),
                                );
                                let mut store = store.lock().unwrap();
                                store.seed_manual_collision(&managed);
                                let committed = tauri::async_runtime::block_on(
                                    crate::services::proxy_config::apply_managed_config(
                                        &store.state,
                                        None,
                                        managed,
                                        || Ok(()),
                                    ),
                                )
                                .unwrap_or_else(|error| {
                                    panic!(
                                        "managed subscription acceptance apply failed for {:?}: {} ({}) {:?}",
                                        managed_debug, error.message, error.code, error.details
                                    )
                                });
                                store.apply_count += 1;
                                store.managed_subscription_id = Some(committed.id.clone());
                                return serde_json::to_value(committed).map_err(|_| {
                                    znet_plugin_sandbox::contract::Error::InvalidOutput
                                });
                            }
                        }
                        if call.method
                            == znet_plugin_sandbox::sdk::Method::SubscriptionMetadataUpdate
                        {
                            if let Some(store) = &dispatch_managed_store {
                                let (input, _) = dispatch_host
                                    .managed_subscription_metadata_with_lease(
                                        &dispatch_plugin,
                                        lease,
                                        call,
                                    )
                                    .map_err(|error| {
                                        eprintln!(
                                            "managed metadata SDK acceptance rejected: {} ({}) {:?}",
                                            error.message, error.code, error.details
                                        );
                                        znet_plugin_sandbox::contract::Error::PermissionDenied
                                    })?;
                                let mut store = store.lock().unwrap();
                                let committed =
                                    crate::services::proxy_config::update_managed_metadata(
                                        &store.state,
                                        None,
                                        input,
                                        || Ok(()),
                                    )
                                    .map_err(|error| {
                                        eprintln!(
                                            "managed metadata persistence acceptance rejected: {} ({}) {:?}",
                                            error.message, error.code, error.details
                                        );
                                        znet_plugin_sandbox::contract::Error::PermissionDenied
                                    })?;
                                store.metadata_update_count += 1;
                                return serde_json::to_value(committed).map_err(|_| {
                                    znet_plugin_sandbox::contract::Error::InvalidOutput
                                });
                            }
                        }
                        if call.method == znet_plugin_sandbox::sdk::Method::SubscriptionSyncComplete {
                            if let Some(store) = &dispatch_managed_store {
                                let (input, request) = dispatch_host
                                    .managed_subscription_sync_complete_with_lease(&dispatch_plugin, lease, call)
                                    .map_err(|_| znet_plugin_sandbox::contract::Error::PermissionDenied)?;
                                let mut store = store.lock().unwrap();
                                let committed =
                                    crate::services::proxy_config::complete_managed_sync(
                                        &store.state,
                                        None,
                                        input,
                                        || lease.check(Some(&request)).map_err(super::io::failure),
                                    ).map_err(|_| znet_plugin_sandbox::contract::Error::PermissionDenied)?;
                                store.sync_complete_count += 1;
                                return serde_json::to_value(committed)
                                    .map_err(|_| znet_plugin_sandbox::contract::Error::InvalidOutput);
                            }
                        }
                        dispatch_host
                            .sdk_call_with_lease(
                                &dispatch_manager,
                                &dispatch_plugin,
                                "provider-source",
                                lease,
                                call,
                                None,
                                None,
                            )
                            .map_err(|_| znet_plugin_sandbox::contract::Error::PermissionDenied)
                    });
                let reply = match result {
                    Ok(value) => serde_json::json!({"version":1,"ok":true,"value":value}),
                    Err(_) => serde_json::json!({
                        "version":1,"ok":false,
                        "error":{"code":"acceptance_host_call_failed","message":"acceptance host call failed"}
                    }),
                };
                serde_json::to_string(&reply)
                    .map_err(|_| znet_plugin_sandbox::contract::Error::InvalidOutput)
            },
        );
        let scheduled_cases = if managed_acceptance {
            vec![
                (
                    "lifecycle.scheduled.sync.source-1".to_owned(),
                    serde_json::json!({"ok":true,"changed":true}),
                ),
                (
                    "lifecycle.scheduled.sync.source-1".to_owned(),
                    serde_json::json!({"ok":true,"changed":false}),
                ),
                (
                    "lifecycle.scheduled.usage.source-1".to_owned(),
                    serde_json::json!({"ok":true,"updated":true}),
                ),
                (
                    "lifecycle.scheduled.usage.source-1".to_owned(),
                    serde_json::json!({"ok":true,"updated":true}),
                ),
                (
                    bootstrap.scheduled_action.clone(),
                    bootstrap.expected.clone(),
                ),
            ]
        } else {
            vec![(
                bootstrap.scheduled_action.clone(),
                bootstrap.expected.clone(),
            )]
        };
        for (action, expected) in scheduled_cases {
            let envelope = znet_plugin_sandbox::runtime::execute_scheduled_for_host_with_input(
                &component,
                &authority,
                serde_json::json!({
                    "configuration": configuration,
                    "state": plugin_state,
                    "invocation": {
                        "action": action.clone(),
                        "payload": {},
                        "now_unix_ms": crate::services::common::now_unix_ms()
                    }
                }),
                std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
                HOST_VERSION,
                dispatcher.clone(),
            )
            .unwrap_or_else(|error| {
                panic!("execute external plugin cross-host scheduled action {action}: {error:?}")
            });
            assert_eq!(envelope["znet_plugin_result"], 1);
            assert_eq!(envelope["value"], expected);
            let updates: BTreeMap<String, Option<String>> =
                serde_json::from_value(envelope["state_updates"].clone()).unwrap();
            namespace::apply_runtime_updates(root.path(), &publisher, &plugin_id, updates).unwrap();
            plugin_state = namespace::runtime_state(root.path(), &publisher, &plugin_id).unwrap();
        }
        let summary = host
            .storage_get(
                &plugin_id,
                namespace::Area::State,
                "source/source-1/messages/summary",
            )
            .unwrap()
            .expect("scheduled message summary update");
        let summary = STANDARD.decode(summary).unwrap();
        assert!(String::from_utf8(summary).unwrap().contains("checked_at"));

        if let Some(store) = &managed_store {
            let usage_error = host
                .storage_get(
                    &plugin_id,
                    namespace::Area::State,
                    "source/source-1/subscription/usage_error",
                )
                .unwrap()
                .expect("scheduled usage error state");
            let usage_error = String::from_utf8(STANDARD.decode(usage_error).unwrap()).unwrap();
            assert_eq!(
                usage_error, "null",
                "real Connect usage refresh reported an error"
            );
            let store = store.lock().unwrap();
            assert_eq!(
                store.apply_count, 1,
                "not_modified content must not reapply the managed configuration"
            );
            assert_eq!(
                store.metadata_update_count, 2,
                "scheduled usage refresh must remain independent of content changes"
            );
            assert_eq!(store.sync_complete_count, 1);
            let configs = store.state.get_proxy_configs().unwrap();
            assert_eq!(configs.len(), 2);
            assert_eq!(
                store
                    .state
                    .get_app_config()
                    .unwrap()
                    .active_proxy_config_id
                    .as_deref(),
                Some("manual-config")
            );
            let manual_profile = configs.iter().find(|p| p.id == "manual-config").unwrap();
            assert!(manual_profile.managed_source.is_none());
            let managed_id = store.managed_subscription_id.clone().unwrap();
            let managed = configs.iter().find(|p| p.id == managed_id).unwrap();
            let sub = managed.subscription.as_ref().unwrap();
            assert_eq!(sub.used_bytes, Some(375));
            assert_eq!(sub.total_bytes, Some(1000));
            assert_eq!(sub.expire_at_unix_ms, Some(1_800_000_000_000));
            assert_eq!(
                managed.managed_source.as_ref().unwrap().plugin_id,
                plugin_id
            );

            let wrong_owner = tauri::async_runtime::block_on(
                crate::services::proxy_config::remove_managed_config(
                    &store.state,
                    None,
                    &managed_id,
                    "org.example.foreign",
                    || Ok(()),
                ),
            )
            .unwrap_err();
            assert_eq!(wrong_owner.code, "conflict");
            tauri::async_runtime::block_on(crate::services::proxy_config::remove_managed_config(
                &store.state,
                None,
                &managed_id,
                &plugin_id,
                || Ok(()),
            ))
            .expect("remove managed subscription with exact package owner");
            let remaining = store.state.get_proxy_configs().unwrap();
            assert_eq!(remaining.len(), 1);
            assert_eq!(remaining[0].id, "manual-config");
            assert_eq!(
                store
                    .state
                    .get_app_config()
                    .unwrap()
                    .active_proxy_config_id
                    .as_deref(),
                Some("manual-config")
            );
        }
    }

    let restarted = Host {
        root: Some(root.path().into()),
        ..Host::default()
    };
    let restarted_manager = Manager::default();
    let restarted_snapshot = restarted.snapshot(&restarted_manager);
    assert_eq!(restarted_snapshot.components.len(), 1);
    assert_eq!(restarted_snapshot.pages.len(), 1);
    assert!(restarted_snapshot.components[0].enabled);
    restarted
        .stop(&restarted_manager, &review.key)
        .expect("stop external plugin after restart");
    assert!(restarted.run(&restarted_manager, review).is_err());
}

#[test]
fn unpublished_local_package_uses_embedded_publisher_trust_and_survives_restart() {
    let root = tempfile::tempdir().unwrap();
    let host = Host {
        root: Some(root.path().into()),
        ..Host::default()
    };
    let manager = Manager::default();
    let source = "pluginInput.configuration";
    let manifest: Manifest = serde_json::from_value(serde_json::json!({
        "schema_version":1,"host":"znet-sink","plugin_id":"org.example.plugin","component_id":"identity","version":"1.0.0","requires_host":format!("={HOST_VERSION}"),"api_version":1,"runtime":"javascript-v1","minimum_isolation":"vm","targets":"any","required":[],"optional":[],"source_sha256":sha256(source.as_bytes()),"limits":Limits::default()
    })).unwrap();
    let payload = Payload {
        schema_version: 1,
        host: "znet-sink".into(),
        plugin_id: "org.example.plugin".into(),
        version: "1.0.0".into(),
        components: vec![SourceComponent {
            manifest,
            source: source.into(),
        }],
        pages: vec![package::SourcePage {
            id: "manage".into(),
            title: "Manage".into(),
            kind: package::PageKind::Management,
            html: "<!doctype html><button>Sign in</button>".into(),
        }],
        widgets: Vec::new(),
    };
    let bytes = package::sign_with_registration(
        &serde_json::to_vec(&payload).unwrap(),
        &SEED,
        registration(),
    )
    .unwrap();
    let review = host
        .preview_local_bytes(&manager, &bytes, "org.example.plugin")
        .unwrap();
    assert!(review.first_install);
    assert!(review.local_trust);
    assert!(review.requires_approval);
    assert_eq!(
        review.requested_surfaces,
        vec!["znet-sink.ui.management.v1"]
    );
    assert!(host
        .install_local_bytes(&manager, &bytes, "org.example.plugin", None)
        .is_err());
    let installed = host
        .install_local_bytes(
            &manager,
            &bytes,
            "org.example.plugin",
            Some(&review.candidate_digest),
        )
        .unwrap();
    assert_eq!(installed.components.len(), 1);
    assert_eq!(installed.pages.len(), 1);

    let restarted = Host {
        root: Some(root.path().into()),
        ..Host::default()
    };
    let snapshot = restarted.snapshot(&Manager::default());
    assert_eq!(snapshot.components.len(), 1);
    assert_eq!(snapshot.pages.len(), 1);
}

#[test]
fn marketplace_ceiling_failures_are_reported_as_specific_install_errors() {
    assert!(
        io::failure("package page exceeds registered surface ceiling")
            .message
            .contains("管理页面超出线上插件登记范围")
    );
    assert!(io::failure("package exceeds registered capability ceiling")
        .message
        .contains("权限超出线上插件登记范围"));
}

#[test]
fn legacy_local_package_uses_cached_key_without_marketplace_surface_ceiling() {
    let root = tempfile::tempdir().unwrap();
    let host = Host {
        root: Some(root.path().into()),
        ..Host::default()
    };
    let manager = Manager::default();
    let source = "pluginInput.configuration";
    let manifest: Manifest = serde_json::from_value(serde_json::json!({
        "schema_version":1,"host":"znet-sink","plugin_id":"org.example.plugin","component_id":"identity","version":"1.0.0","requires_host":format!("={HOST_VERSION}"),"api_version":1,"runtime":"javascript-v1","minimum_isolation":"vm","targets":"any","required":[],"optional":[],"source_sha256":sha256(source.as_bytes()),"limits":Limits::default()
    })).unwrap();
    let payload = Payload {
        schema_version: 1,
        host: "znet-sink".into(),
        plugin_id: "org.example.plugin".into(),
        version: "1.0.0".into(),
        components: vec![SourceComponent {
            manifest,
            source: source.into(),
        }],
        pages: vec![package::SourcePage {
            id: "manage".into(),
            title: "Manage".into(),
            kind: package::PageKind::Management,
            html: "<!doctype html><button>Sign in</button>".into(),
        }],
        widgets: Vec::new(),
    };
    let bytes = package::sign(&serde_json::to_vec(&payload).unwrap(), &SEED).unwrap();
    let directory = Directory {
        snapshot_version: None,
        schema_version: 2,
        host: "znet-sink".into(),
        plugins: vec![registration()],
    };
    assert!(package::verify(&bytes, &directory.plugins[0]).is_err());
    local_state::save_directory(root.path(), &directory).unwrap();
    let review = host
        .preview_local_bytes(&manager, &bytes, "org.example.plugin")
        .unwrap();
    assert!(review.requires_approval);
    assert_eq!(
        review.requested_surfaces,
        vec!["znet-sink.ui.management.v1"]
    );
}
#[test]
fn signed_install_review_authorize_real_vm_and_stop_share_the_client_manager() {
    let (_root, host, manager) = setup(false);
    let installed = host.snapshot(&manager);
    assert_eq!(installed.components[0].description, "Test");
    assert_eq!(
        installed.components[0].repository,
        "https://github.com/example/plugin"
    );
    assert_eq!(installed.components[0].license, "MIT");
    let review = approve(&host, &manager);
    let result = host.run(&manager, review.clone()).unwrap();
    assert_eq!(result["plugin_id"], "org.example.plugin");
    assert!(manager
        .operations()
        .iter()
        .any(|o| o.capability == "plugin.self.read"));
    host.stop(&manager, &review.key).unwrap();
    assert!(host.run(&manager, review).is_err());
}
#[test]
fn declared_permission_ceiling_and_forged_grants_are_denied() {
    let (_root, host, manager) = setup(false);
    let review = host.snapshot(&manager).components[0]
        .review
        .clone()
        .unwrap();
    assert!(host
        .authorize(
            &manager,
            review,
            vec![Request {
                capability: Capability::NetworkGet,
                scope: "https://example.org".into()
            }]
        )
        .is_err());
}

#[test]
fn managed_metadata_call_derives_plugin_identity_and_obeys_revocation() {
    use znet_plugin_sandbox::sdk::{Budget, Call, Method, SDK_VERSION};

    let request = Request {
        capability: Capability::SubscriptionsManage,
        scope: "self".into(),
    };
    let (_root, host, manager) = setup_component("true", serde_json::to_value(&request).unwrap());
    let call = || Call {
        version: SDK_VERSION,
        request: request.clone(),
        method: Method::SubscriptionMetadataUpdate,
        budget: Budget::default(),
        arguments: serde_json::json!({
            "providerId": "https://example.com",
            "remoteSubscriptionId": "1",
            "usage": {
                "usedBytes": 123,
                "totalBytes": 1000,
                "expireAtUnixMs": 1_800_000_000_000u64
            }
        }),
    };

    assert!(host
        .prepare_managed_subscription_metadata_update(
            &manager,
            "org.example.plugin",
            "identity",
            call(),
        )
        .is_err());

    let review = approve(&host, &manager);
    let prepared = host
        .prepare_managed_subscription_metadata_update(
            &manager,
            "org.example.plugin",
            "identity",
            call(),
        )
        .unwrap();
    assert_eq!(prepared.input.plugin_id, "org.example.plugin");

    host.revoke_permissions(&manager, &review.key).unwrap();
    assert!(host
        .prepare_managed_subscription_metadata_update(
            &manager,
            "org.example.plugin",
            "identity",
            call(),
        )
        .is_err());
}
#[test]
fn managed_sync_completion_derives_plugin_identity_and_obeys_revocation() {
    use znet_plugin_sandbox::sdk::{Budget, Call, Method, SDK_VERSION};

    let request = Request {
        capability: Capability::SubscriptionsManage,
        scope: "self".into(),
    };
    let (_root, host, manager) = setup_component("true", serde_json::to_value(&request).unwrap());
    let call = || Call {
        version: SDK_VERSION,
        request: request.clone(),
        method: Method::SubscriptionSyncComplete,
        budget: Budget::default(),
        arguments: serde_json::json!({
            "providerId": "https://example.com",
            "remoteSubscriptionId": "1",
            "revision": "rev-2"
        }),
    };

    assert!(host
        .prepare_managed_subscription_sync_complete(
            &manager,
            "org.example.plugin",
            "identity",
            call(),
        )
        .is_err());

    let review = approve(&host, &manager);
    let prepared = host
        .prepare_managed_subscription_sync_complete(
            &manager,
            "org.example.plugin",
            "identity",
            call(),
        )
        .unwrap();
    assert_eq!(prepared.input.plugin_id, "org.example.plugin");
    assert_eq!(prepared.input.revision.as_deref(), Some("rev-2"));
    let mut forged = call();
    forged.arguments["pluginId"] = serde_json::json!("another-plugin");
    assert!(host
        .prepare_managed_subscription_sync_complete(
            &manager,
            "org.example.plugin",
            "identity",
            forged,
        )
        .is_err());

    assert!(prepared.authorization.check().is_ok());
    host.revoke_permissions(&manager, &review.key).unwrap();
    assert!(prepared.authorization.check().is_err());
    assert!(host
        .prepare_managed_subscription_sync_complete(
            &manager,
            "org.example.plugin",
            "identity",
            call(),
        )
        .is_err());
}
#[test]
fn tampering_or_registry_withdrawal_revokes_an_already_authorized_component() {
    for tamper in [false, true] {
        let (root, host, manager) = setup(false);
        let review = approve(&host, &manager);
        if tamper {
            std::fs::write(root.path().join("installed.json"), b"invalid").unwrap();
        } else {
            host.state
                .lock()
                .unwrap()
                .directory
                .as_mut()
                .unwrap()
                .plugins
                .clear();
        }
        assert!(host.run(&manager, review.clone()).is_err());
        assert!(manager.component_snapshots().iter().all(|p| !p.enabled));
    }
}
#[test]
fn legacy_uninstall_cannot_execute_cleanup_or_remove_installed_material() {
    let (root, host, manager) = setup(false);
    let _review = approve(&host, &manager);
    let called = std::cell::Cell::new(false);
    let before = std::fs::read(root.path().join("installed.json")).unwrap();
    let error = host
        .uninstall(&manager, "org.example.plugin", || {
            called.set(true);
            Ok(())
        })
        .err()
        .unwrap();
    assert_eq!(error.code, "plugin_uninstall_preview_required");
    assert!(!called.get());
    assert_eq!(
        std::fs::read(root.path().join("installed.json")).unwrap(),
        before
    );
    let restarted = Host {
        root: Some(root.path().into()),
        ..Default::default()
    };
    let snapshot = restarted.snapshot(&Manager::default());
    assert!(snapshot.checked);
    assert_eq!(snapshot.components.len(), 1);
    assert!(snapshot.components[0].enabled);
}

#[test]
fn signed_network_component_requires_approval_and_stop_prevents_more_requests() {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let call = serde_json::json!({"capability":"network.request","scope":origin,"url":origin,"method":"POST","body":"sample"});
    let source = format!(
        "JSON.parse(hostCall({})).status",
        serde_json::to_string(&call.to_string()).unwrap()
    );
    let (_root, host, manager) = setup_component(
        &source,
        serde_json::json!({"capability":"network.request","scope":origin}),
    );
    assert!(host.snapshot(&manager).components[0].permissions[0].supported);
    let review = approve(&host, &manager);
    listener.set_nonblocking(true).unwrap();
    assert!(matches!(listener.accept(), Err(e) if e.kind() == std::io::ErrorKind::WouldBlock));
    let server = std::thread::spawn(move || {
        let until = Instant::now() + std::time::Duration::from_secs(5);
        let mut stream = loop {
            match listener.accept() {
                Ok((stream, _)) => break stream,
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock && Instant::now() < until => {
                    std::thread::sleep(std::time::Duration::from_millis(5))
                }
                Err(e) => panic!("request did not arrive: {e}"),
            }
        };
        stream.set_nonblocking(false).unwrap();
        stream
            .set_read_timeout(Some(std::time::Duration::from_secs(5)))
            .unwrap();
        let mut request = Vec::new();
        while !request.ends_with(b"sample") {
            let mut buf = [0; 1024];
            let n = stream.read(&mut buf).unwrap();
            assert!(n > 0);
            request.extend_from_slice(&buf[..n]);
        }
        assert!(request.starts_with(b"POST / HTTP/1.1"));
        stream
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}")
            .unwrap();
        listener
    });
    assert_eq!(
        host.run(&manager, review.clone()).unwrap(),
        serde_json::json!(200)
    );
    let listener = server.join().unwrap();
    host.stop(&manager, &review.key).unwrap();
    assert!(host.run(&manager, review).is_err());
    assert!(matches!(listener.accept(), Err(e) if e.kind() == std::io::ErrorKind::WouldBlock));
}

#[test]
fn verified_install_upgrade_preserves_compatible_consent_and_invalid_bytes_preserve_current() {
    let (_root, host, manager) = setup(false);
    let old_review = approve(&host, &manager);
    let directory = host
        .state
        .lock()
        .unwrap()
        .directory
        .as_ref()
        .unwrap()
        .clone();
    let mut manifest = host
        .state
        .lock()
        .unwrap()
        .loaded
        .values()
        .next()
        .unwrap()
        .component
        .manifest()
        .clone();
    manifest.version = "1.1.0".into();
    let source = "JSON.parse(hostCall('{\"capability\":\"plugin.self.read\",\"scope\":\"self\"}'))";
    let payload = Payload {
        schema_version: 1,
        host: "znet-sink".into(),
        plugin_id: "org.example.plugin".into(),
        version: "1.1.0".into(),
        components: vec![SourceComponent {
            manifest,
            source: source.into(),
        }],
        pages: Vec::new(),
        widgets: Vec::new(),
    };
    let bytes = package::sign(&serde_json::to_vec(&payload).unwrap(), &SEED).unwrap();
    assert!(host
        .install_bytes(
            &manager,
            b"invalid",
            directory.clone(),
            "org.example.plugin",
            None,
        )
        .is_err());
    assert_eq!(host.snapshot(&manager).components[0].version, "1.0.0");
    assert!(host.snapshot(&manager).components[0].enabled);
    let next = host
        .install_bytes(
            &manager,
            &bytes,
            directory.clone(),
            "org.example.plugin",
            None,
        )
        .unwrap();
    assert_eq!(next.components[0].version, "1.1.0");
    assert!(next.components[0].enabled);
    assert!(host.run(&manager, old_review).is_err());
    assert!(host
        .install_bytes(&manager, &bytes, directory, "org.example.plugin", None,)
        .is_err());
    assert_eq!(host.snapshot(&manager).components[0].version, "1.1.0");
}

#[test]
fn removing_a_declared_permission_retracts_its_grant_and_preserves_enabled_intent() {
    let (root, host, manager) = setup(false);
    approve(&host, &manager);
    let directory = host.state.lock().unwrap().directory.clone().unwrap();
    let mut manifest = host
        .state
        .lock()
        .unwrap()
        .loaded
        .values()
        .next()
        .unwrap()
        .component
        .manifest()
        .clone();
    manifest.version = "1.1.0".into();
    manifest.required.clear();
    let source = "true";
    manifest.source_sha256 = sha256(source.as_bytes());
    let payload = Payload {
        schema_version: 1,
        host: "znet-sink".into(),
        plugin_id: "org.example.plugin".into(),
        version: "1.1.0".into(),
        components: vec![SourceComponent {
            manifest,
            source: source.into(),
        }],
        pages: Vec::new(),
        widgets: Vec::new(),
    };
    let bytes = package::sign(&serde_json::to_vec(&payload).unwrap(), &SEED).unwrap();
    let review = host
        .preview_bytes(&bytes, &directory, "org.example.plugin")
        .unwrap();
    assert_eq!(review.added_permissions.len(), 0);
    assert_eq!(review.removed_permissions.len(), 1);
    let next = host
        .install_bytes(&manager, &bytes, directory, "org.example.plugin", None)
        .unwrap();
    assert!(next.components[0].enabled);
    assert!(next.components[0].permissions.is_empty());
    let consent = local_state::restrict_consent(
        root.path(),
        &publisher_fingerprint(&registration()).unwrap(),
        "org.example.plugin",
        "identity",
        &BTreeSet::new(),
    )
    .unwrap();
    assert!(consent.enabled);
    assert!(consent.grants.is_empty());
    assert!(consent.approved_declaration.is_empty());
}

#[test]
fn unchanged_permission_upgrade_keeps_a_stopped_component_stopped() {
    let (_root, host, manager) = setup(false);
    let review = approve(&host, &manager);
    host.stop(&manager, &review.key).unwrap();
    let directory = host.state.lock().unwrap().directory.clone().unwrap();
    let mut manifest = host
        .state
        .lock()
        .unwrap()
        .loaded
        .values()
        .next()
        .unwrap()
        .component
        .manifest()
        .clone();
    manifest.version = "1.1.0".into();
    let source = "true";
    manifest.source_sha256 = sha256(source.as_bytes());
    let payload = Payload {
        schema_version: 1,
        host: "znet-sink".into(),
        plugin_id: "org.example.plugin".into(),
        version: "1.1.0".into(),
        components: vec![SourceComponent {
            manifest,
            source: source.into(),
        }],
        pages: Vec::new(),
        widgets: Vec::new(),
    };
    let bytes = package::sign(&serde_json::to_vec(&payload).unwrap(), &SEED).unwrap();
    let next = host
        .install_bytes(&manager, &bytes, directory, "org.example.plugin", None)
        .unwrap();
    assert!(!next.components[0].enabled);
    assert!(next.components[0].permissions[0].granted);
}

#[test]
fn opaque_plugin_state_is_namespaced_bounded_and_survives_restart() {
    let (root, host, manager) = setup(false);
    let value = STANDARD.encode(br#"{"device_credential":"opaque"}"#);
    host.storage_put(
        "org.example.plugin",
        namespace::Area::State,
        "session/device".into(),
        value.clone(),
    )
    .unwrap();
    assert_eq!(
        host.storage_get(
            "org.example.plugin",
            namespace::Area::State,
            "session/device",
        )
        .unwrap(),
        Some(value.clone())
    );
    assert!(host
        .storage_put(
            "org.example.plugin",
            namespace::Area::State,
            "../escape".into(),
            value.clone(),
        )
        .is_err());
    assert!(host
        .storage_put(
            "org.example.plugin",
            namespace::Area::State,
            "too-large".into(),
            STANDARD.encode(vec![0u8; 128 * 1024 + 1]),
        )
        .is_err());

    let restarted = Host {
        root: Some(root.path().into()),
        ..Host::default()
    };
    let restarted_manager = Manager::default();
    assert!(restarted.snapshot(&restarted_manager).checked);
    assert_eq!(
        restarted
            .storage_get(
                "org.example.plugin",
                namespace::Area::State,
                "session/device",
            )
            .unwrap(),
        Some(value)
    );
    drop(manager);
}

#[test]
fn permission_expanding_upgrade_requires_package_specific_confirmation() {
    let (_root, host, manager) = setup(false);
    approve(&host, &manager);
    let directory = host.state.lock().unwrap().directory.clone().unwrap();
    let mut manifest = host
        .state
        .lock()
        .unwrap()
        .loaded
        .values()
        .next()
        .unwrap()
        .component
        .manifest()
        .clone();
    manifest.version = "1.1.0".into();
    manifest.optional.push(Request {
        capability: Capability::NetworkGet,
        scope: "https://example.org".into(),
    });
    let source = "JSON.parse(hostCall('{\"capability\":\"plugin.self.read\",\"scope\":\"self\"}'))";
    let payload = Payload {
        schema_version: 1,
        host: "znet-sink".into(),
        plugin_id: "org.example.plugin".into(),
        version: "1.1.0".into(),
        components: vec![SourceComponent {
            manifest,
            source: source.into(),
        }],
        pages: Vec::new(),
        widgets: Vec::new(),
    };
    let bytes = package::sign(&serde_json::to_vec(&payload).unwrap(), &SEED).unwrap();
    let review = host
        .preview_bytes(&bytes, &directory, "org.example.plugin")
        .unwrap();
    assert_eq!(review.added_permissions.len(), 1);
    assert!(host
        .install_bytes(
            &manager,
            &bytes,
            directory.clone(),
            "org.example.plugin",
            None,
        )
        .is_err());
    assert_eq!(host.snapshot(&manager).components[0].version, "1.0.0");

    let next = host
        .install_bytes(
            &manager,
            &bytes,
            directory,
            "org.example.plugin",
            Some(&review.candidate_digest),
        )
        .unwrap();
    assert_eq!(next.components[0].version, "1.1.0");
    assert!(!next.components[0].enabled);
    assert_eq!(
        next.components[0]
            .permissions
            .iter()
            .filter(|permission| permission.granted)
            .count(),
        1
    );
}

#[test]
fn enabled_startup_hook_restores_consent_and_atomically_updates_opaque_state() {
    let root = tempfile::tempdir().unwrap();
    let host = Host {
        root: Some(root.path().into()),
        ..Host::default()
    };
    let manager = Manager::default();
    let next_value = STANDARD.encode(b"renewed-device-credential");
    let source = format!(
        "pluginInput.invocation.action === 'lifecycle.host_start' ? ({{znet_plugin_result:1,state_updates:{{'session/device':{}}},value:{{restored:true}}}}) : null",
        serde_json::to_string(&next_value).unwrap()
    );
    let manifest: Manifest = serde_json::from_value(serde_json::json!({
        "schema_version":1,"host":"znet-sink","plugin_id":"org.example.plugin","component_id":"identity","version":"1.0.0","requires_host":format!("={HOST_VERSION}"),"api_version":1,"runtime":"javascript-v1","minimum_isolation":"vm","targets":"any",
        "required":[{"capability":"plugin.self.read","scope":"self"}],"optional":[],"lifecycle":["host_start"],"source_sha256":sha256(source.as_bytes()),"limits":Limits::default()
    })).unwrap();
    let payload = Payload {
        schema_version: 1,
        host: "znet-sink".into(),
        plugin_id: "org.example.plugin".into(),
        version: "1.0.0".into(),
        components: vec![SourceComponent { manifest, source }],
        pages: Vec::new(),
        widgets: Vec::new(),
    };
    let bytes = package::sign(&serde_json::to_vec(&payload).unwrap(), &SEED).unwrap();
    let directory = Directory {
        snapshot_version: None,
        schema_version: 2,
        host: "znet-sink".into(),
        plugins: vec![registration()],
    };
    host.store()
        .unwrap()
        .install(
            &bytes,
            &directory.plugins[0],
            &Target::native_desktop().unwrap(),
            HOST_VERSION,
        )
        .unwrap();
    local_state::save_directory(root.path(), &directory).unwrap();
    host.state.lock().unwrap().directory = Some(directory);
    host.rescan(&manager, &host.store().unwrap()).unwrap();
    approve(&host, &manager);
    host.storage_put(
        "org.example.plugin",
        namespace::Area::State,
        "session/device".into(),
        STANDARD.encode(b"expired"),
    )
    .unwrap();

    let restarted = Host {
        root: Some(root.path().into()),
        ..Host::default()
    };
    let restarted_manager = Manager::default();
    restarted.start_enabled(&restarted_manager);
    assert_eq!(
        restarted
            .storage_get(
                "org.example.plugin",
                namespace::Area::State,
                "session/device",
            )
            .unwrap(),
        Some(next_value)
    );
}

#[path = "tests/execution_boundary.rs"]
mod execution_boundary;

#[test]
fn vault_compare_exchange_rejects_stale_updates_and_write_only_grants() {
    use serde_json::json;
    for allow_read in [false, true] {
        let write = json!({"capability":"secrets.persistent.write","scope":"self"});
        let mut grants = vec![write.clone()];
        if allow_read {
            grants.push(json!({"capability":"secrets.persistent.read","scope":"self"}));
        }
        let (_root, host, manager) = setup_component("42", json!(grants));
        let review = host.snapshot(&manager).components.remove(0).review.unwrap();
        host.authorize(
            &manager,
            review,
            serde_json::from_value(json!(grants)).unwrap(),
        )
        .unwrap();
        let replace = |expected: &str, value: &str| {
            let call = serde_json::from_value(json!({
                "version":1, "request":write, "method":"persistent_secret_compare_exchange",
                "arguments":{"key":"demo","expectedBase64":expected,"valueBase64":value}
            }))
            .unwrap();
            host.sdk_call(&manager, "org.example.plugin", "identity", call)
        };
        if !allow_read {
            assert!(replace("", "YQ==").is_err());
            assert!(host
                .vault_get("org.example.plugin", "demo")
                .unwrap()
                .is_none());
            continue;
        }
        assert_eq!(replace("", "YQ==").unwrap(), true);
        assert_eq!(replace("", "Yg==").unwrap(), false);
        assert_eq!(replace("YQ==", "Yg==").unwrap(), true);
        assert_eq!(replace("YQ==", "Yw==").unwrap(), false);
        assert!(replace("Yg==", "").is_err());
        assert_eq!(
            host.vault_get("org.example.plugin", "demo")
                .unwrap()
                .unwrap()
                .as_slice(),
            b"b"
        );
    }
}

#[test]
fn state_compare_exchange_publishes_together_and_requires_read() {
    use serde_json::json;
    for read in [false, true] {
        let write = json!({"capability":"plugin.storage.write","scope":"self"});
        let mut grants = vec![write.clone()];
        if read {
            grants.push(json!({"capability":"plugin.storage.read","scope":"self"}));
        }
        let (_root, host, manager) = setup_component("42", json!(grants));
        let review = host.snapshot(&manager).components.remove(0).review.unwrap();
        host.authorize(
            &manager,
            review,
            serde_json::from_value(json!(grants)).unwrap(),
        )
        .unwrap();
        let replace = |old: Option<&str>, value: &str| {
            let call = serde_json::from_value(json!({
                "version":1, "request":write, "method":"storage_compare_exchange",
                "arguments":{"key":"binding","expected":old,"updates":{"binding":value,"revision":value}}
            })).unwrap();
            host.sdk_call(&manager, "org.example.plugin", "identity", call)
        };
        if !read {
            assert!(replace(None, "YQ==").is_err());
            continue;
        }
        assert_eq!(replace(None, "YQ==").unwrap(), true);
        assert_eq!(replace(Some("YQ=="), "Yg==").unwrap(), true);
        assert_eq!(replace(Some("YQ=="), "Yw==").unwrap(), false);
        assert_eq!(
            host.storage_get("org.example.plugin", namespace::Area::State, "revision")
                .unwrap()
                .as_deref(),
            Some("Yg==")
        );
    }
}

#[test]
fn device_key_lookup_does_not_recreate_a_missing_identity() {
    use serde_json::json;
    let grant = json!({"capability":"crypto.device.use","scope":"self"});
    let (_root, host, manager) = setup_component("42", json!([grant]));
    let review = host.snapshot(&manager).components.remove(0).review.unwrap();
    host.authorize(
        &manager,
        review,
        serde_json::from_value(json!([grant])).unwrap(),
    )
    .unwrap();
    let call = |method: &str, args: serde_json::Value| {
        let request = serde_json::from_value(
            json!({"version":1,"request":grant,"method":method,"arguments":args}),
        )
        .unwrap();
        host.sdk_call(&manager, "org.example.plugin", "identity", request)
            .unwrap()
    };
    let lookup = || {
        call(
            "crypto_key_generate",
            json!({"keyName":"device","existingOnly":true}),
        )
    };
    assert!(lookup().is_null());
    assert!(lookup().is_null());
    let created = call("crypto_key_generate", json!({"keyName":"device"}));
    assert!(!created.is_null());
    assert_eq!(lookup(), created);
    let random = || {
        STANDARD
            .decode(
                call("crypto_random", json!({}))["randomBase64"]
                    .as_str()
                    .unwrap(),
            )
            .unwrap()
    };
    assert_eq!(random().len(), 32);
    assert_ne!(random(), random());
}

#[test]
fn successful_one_shot_responses_release_handles_across_many_sources() {
    use hpke::{
        aead::ChaCha20Poly1305, kdf::HkdfSha256, kem::X25519HkdfSha256 as Kem, setup_sender,
        Deserializable, Kem as KemTrait, OpModeS, Serializable,
    };
    use serde_json::json;
    let grant = json!({"capability":"crypto.device.use","scope":"self"});
    let (_root, host, manager) = setup_component("42", json!([grant]));
    let review = host.snapshot(&manager).components.remove(0).review.unwrap();
    host.authorize(
        &manager,
        review,
        serde_json::from_value(json!([grant])).unwrap(),
    )
    .unwrap();
    let call = |method: &str, arguments: serde_json::Value| {
        let call = serde_json::from_value(
            json!({"version":1,"request":grant,"method":method,"arguments":arguments}),
        )
        .unwrap();
        host.sdk_call(&manager, "org.example.plugin", "identity", call)
    };
    assert!(call("crypto_hpke_key_generate", json!({"lifetimeMs":600001})).is_err());
    let (sk, pk) = Kem::gen_keypair();
    for index in 0..65 {
        let key = call("crypto_hpke_key_generate", json!({"lifetimeMs":150000})).unwrap();
        let bytes = STANDARD
            .decode(key["publicKeyBase64"].as_str().unwrap())
            .unwrap();
        let recipient =
            <<Kem as KemTrait>::PublicKey as Deserializable>::from_bytes(&bytes).unwrap();
        let (encap, mut sender) = setup_sender::<ChaCha20Poly1305, HkdfSha256, Kem>(
            &OpModeS::Auth((sk.clone(), pk.clone())),
            &recipient,
            b"",
        )
        .unwrap();
        let sealed = sender.seal(b"reply", b"").unwrap();
        let mut args = json!({"privateKeyHandle":key["privateKeyHandle"],"senderPublicKeyBase64":STANDARD.encode(pk.to_bytes()),
            "infoBase64":"","aadBase64":"","encapsulationBase64":STANDARD.encode(encap.to_bytes()),"ciphertextBase64":STANDARD.encode(sealed)});
        if index == 0 {
            assert!(call("crypto_hpke_open", args.clone()).is_ok());
        }
        args["releaseOnSuccess"] = json!(true);
        assert_eq!(
            call("crypto_hpke_open", args.clone()).unwrap()["plaintextBase64"],
            STANDARD.encode(b"reply")
        );
        if index == 0 {
            assert!(call("crypto_hpke_open", args).is_err());
        }
    }
}
