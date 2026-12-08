use tauri::State;

use crate::errors::AppResult;
use crate::models::{
    capability::{
        CapabilityItem, GuiCapabilitySnapshot, InteractionPresentation, InteractionSurfaceItem,
        InteractionSurfaceSnapshot,
    },
    proxy_config::ProxyConfigCapabilities,
};
use crate::services::common::{self, lock};
use crate::services::interaction_mode;
use crate::state::app_state::AppState;

/// How long to keep zero_features cached before re-querying the core.
const ZERO_FEATURES_CACHE_TTL_MS: u64 = 30_000;

pub fn snapshot(state: State<'_, AppState>) -> AppResult<GuiCapabilitySnapshot> {
    let profiles = lock(state.proxy_configs(), "proxy_config")?;
    let active = profiles.iter().find(|profile| profile.active);
    let active_capabilities = active
        .map(|profile| profile.capabilities.clone())
        .unwrap_or_default();
    let missing_active_reason = active
        .is_none()
        .then(|| "no active proxy config".to_string());

    Ok(GuiCapabilitySnapshot {
        management: vec![
            enabled("proxyConfig"),
            enabled("subscriptions"),
            enabled("appLogs"),
            enabled("coreLogs"),
            enabled("appConfig"),
            enabled("ruleSets"),
        ],
        proxy_features: proxy_feature_items(&active_capabilities, missing_active_reason),
        active_proxy_config_id: active.map(|profile| profile.id.clone()),
        active_proxy_config_capabilities: active_capabilities,
    })
}

pub async fn interaction_surface(
    state: State<'_, AppState>,
    presentation: Option<InteractionPresentation>,
) -> AppResult<InteractionSurfaceSnapshot> {
    let start = std::time::Instant::now();

    let ui_mode = interaction_mode::current_ui_mode(state.inner())?;
    let mobile_presentation = cfg!(any(target_os = "android", target_os = "ios"))
        || matches!(presentation, Some(InteractionPresentation::Mobile));
    let is_pro = full_management_presentation(&ui_mode, presentation);
    let zero_features = cached_or_query_zero_features(state.inner()).await;
    let ui = lock(state.app_config(), "app_config")?.ui.clone();
    let (has_active_config, has_endpoints) = {
        let profiles = lock(state.proxy_configs(), "proxy_config")?;
        let active = profiles.iter().find(|profile| profile.active);
        (
            active.is_some(),
            active
                .and_then(|profile| profile.content.as_ref())
                .is_some_and(has_declared_endpoints),
        )
    };

    crate::services::logs::znet_log(
        Some(state.inner()),
        crate::models::logs::LogLevel::Debug,
        format!(
            "interaction_surface: mode={ui_mode}, {} features, took {:?}",
            zero_features.len(),
            start.elapsed(),
        ),
    );

    Ok(InteractionSurfaceSnapshot {
        ui_mode,
        navigation: navigation_items(
            is_pro,
            if mobile_presentation {
                &[]
            } else {
                &ui.hidden_menu_keys
            },
            has_active_config,
            mobile_presentation || endpoints_menu_visible(&ui, has_endpoints),
        ),
        actions: action_items(is_pro, &zero_features),
        features: feature_surface_items(is_pro, &zero_features),
    })
}

/// Mobile changes presentation, not authority. Mutations still check native
/// platform support, Zero capabilities, resource scope and kernel permissions.
fn full_management_presentation(
    ui_mode: &str,
    presentation: Option<InteractionPresentation>,
) -> bool {
    cfg!(any(target_os = "android", target_os = "ios"))
        || matches!(presentation, Some(InteractionPresentation::Mobile))
        || interaction_mode::is_pro_mode(ui_mode)
}

/// Return cached zero_features if fresh enough, otherwise query the core and update the cache.
///
/// Skips the core IPC entirely when the core process is not running.
async fn cached_or_query_zero_features(state: &AppState) -> Vec<String> {
    if cfg!(any(target_os = "android", target_os = "ios")) {
        // Until the native runtime bridge exists, client navigation remains
        // available without querying or restoring a desktop core cache.
        return Vec::new();
    }
    let now = common::now_unix_ms();

    // Check cache
    if let Ok(cache) = lock(state.zero_features_cache(), "zero_features_cache") {
        if let Some(ref cached) = *cache {
            if now.saturating_sub(cached.cached_at_unix_ms) < ZERO_FEATURES_CACHE_TTL_MS {
                return cached.features.clone();
            }
        }
    }

    // Try-lock: if the core_process lock is held (kernel starting/stopping),
    // skip IPC immediately instead of blocking the UI thread waiting for the
    // lock.  Fall back to cached or empty features — the interaction surface
    // will be refreshed once the kernel is running and the cache expires.
    let core_running = state
        .runtime_host()
        .try_process_status()
        .map(|process| process.state == crate::models::core_process::CoreProcessState::Running)
        .unwrap_or(false);

    if !core_running {
        crate::services::logs::znet_log(
            Some(state),
            crate::models::logs::LogLevel::Debug,
            "zero_features: core not running (or lock held), skipping IPC query",
        );
        if let Ok(cache) = lock(state.zero_features_cache(), "zero_features_cache") {
            if let Some(ref cached) = *cache {
                return cached.features.clone();
            }
        }
        return Vec::new();
    }

    // Cache miss + core running — query core
    let query_start = std::time::Instant::now();
    let features = {
        let opts = crate::services::core_config::ipc_options_from_app_config(
            &lock(state.app_config(), "app_config")
                .map(|c| c.core.clone())
                .unwrap_or_default(),
        );
        crate::kernel::zero::queries::capability_feature_keys(Some(opts))
    }
    .await
    .unwrap_or_default();
    crate::services::logs::znet_log(
        Some(state),
        crate::models::logs::LogLevel::Debug,
        format!(
            "zero_features cache miss: core query took {:?}, got {} features",
            query_start.elapsed(),
            features.len(),
        ),
    );

    // Update cache
    if let Ok(mut cache) = lock(state.zero_features_cache(), "zero_features_cache") {
        *cache = Some(crate::state::app_state::ZeroFeaturesCache {
            features: features.clone(),
            cached_at_unix_ms: now,
        });
    }

    features
}

fn proxy_feature_items(
    capabilities: &ProxyConfigCapabilities,
    missing_active_reason: Option<String>,
) -> Vec<CapabilityItem> {
    vec![
        feature(
            "routing",
            capabilities.has_route_rules,
            &missing_active_reason,
        ),
        feature(
            "ruleSets",
            capabilities.has_rule_sets,
            &missing_active_reason,
        ),
        feature(
            "selector",
            capabilities.has_selector,
            &missing_active_reason,
        ),
        feature("urlTest", capabilities.has_url_test, &missing_active_reason),
    ]
}

fn enabled(key: &str) -> CapabilityItem {
    CapabilityItem {
        key: key.to_string(),
        enabled: true,
        reason: None,
    }
}

fn feature(key: &str, enabled: bool, missing_active_reason: &Option<String>) -> CapabilityItem {
    CapabilityItem {
        key: key.to_string(),
        enabled,
        reason: if enabled {
            None
        } else {
            Some(
                missing_active_reason
                    .clone()
                    .unwrap_or_else(|| format!("active proxy config does not define {key}")),
            )
        },
    }
}

fn endpoints_menu_visible(
    ui: &crate::models::app_config::AppUiConfig,
    has_endpoints: bool,
) -> bool {
    ui.endpoints_menu_visible.unwrap_or(has_endpoints)
}

// Detect declarations without relying on a running or reachable kernel.
fn has_declared_endpoints(source: &serde_json::Value) -> bool {
    source["endpoints"].as_array().is_some_and(|rows| {
        rows.iter().any(|row| {
            row["tag"]
                .as_str()
                .is_some_and(|tag| !tag.trim().is_empty())
                && row
                    .pointer("/protocol/type")
                    .and_then(serde_json::Value::as_str)
                    .is_some()
        })
    }) || ["inbounds", "outbounds"].iter().any(|key| {
        source[*key].as_array().is_some_and(|rows| {
            rows.iter().any(|row| {
                row.pointer("/protocol/type")
                    .is_some_and(|protocol| protocol == "wireguard")
            })
        })
    })
}

fn navigation_items(
    is_pro: bool,
    hidden_menu_keys: &[String],
    has_active_config: bool,
    endpoints_visible: bool,
) -> Vec<InteractionSurfaceItem> {
    let mut items = vec![
        shared("overview", "navigation"),
        // 节点菜单：有活跃配置文件时才可见。Profiles（配置）选项卡在 Lite 和 Pro 模式均可访问，
        // 用于选择/激活配置 → 激活后节点菜单自动显示。
        has_config("nodes", "navigation", has_active_config),
        detailed("endpoints", "navigation", is_pro),
        shared("profiles", "navigation"),
        detailed("rules", "navigation", is_pro),
        detailed("connections", "navigation", is_pro),
        shared("logs", "navigation"),
        shared("plugins", "navigation"),
        shared("settings", "navigation"),
        // Detailed pages are hidden from compact navigation, but stay usable.
        detailed("debug", "navigation", is_pro),
    ];

    for item in &mut items {
        if item.key == "endpoints" && is_pro && !endpoints_visible {
            item.visible = false;
            item.reason =
                Some("hidden by endpoint menu preference or active configuration".to_string());
        }
        if item.key != "settings"
            && hidden_menu_keys
                .iter()
                .any(|key| key.eq_ignore_ascii_case(&item.key))
        {
            item.visible = false;
            item.reason = Some("hidden by ui.hiddenMenuKeys".to_string());
        }
    }

    items
}

fn action_items(is_pro: bool, zero_features: &[String]) -> Vec<InteractionSurfaceItem> {
    vec![
        shared("core.process.status", "action"),
        shared("core.process.start", "action"),
        shared("core.process.stop", "action"),
        shared("core.overview", "action"),
        shared("core.health", "action"),
        shared("selfTest.snapshot", "action"),
        feature_required(
            "core.capabilities",
            "action",
            is_pro,
            zero_features,
            &["query"],
        ),
        feature_required(
            "core.stats",
            "action",
            true,
            zero_features,
            &["query", "runtime_snapshot"],
        ),
        feature_required(
            "tun.status",
            "action",
            is_pro,
            zero_features,
            &["tun", "tun-status", "tun-snapshot"],
        ),
        feature_required(
            "stack.status",
            "action",
            is_pro,
            zero_features,
            &["system-stack", "stack", "stack-status"],
        ),
        feature_required(
            "traffic.snapshot",
            "action",
            true,
            zero_features,
            &["query", "runtime_snapshot"],
        ),
        shared("systemProxy.status", "action"),
        shared("systemProxy.enable", "action"),
        shared("systemProxy.disable", "action"),
        shared("subscriptions.list", "action"),
        shared("subscriptions.sync", "action"),
        // Lite-mode subscriptions need read-only profile metadata to display
        // and preserve their target association. Actions are independent of layout.
        shared("proxyConfig.list", "action"),
        shared("proxyConfig.get", "action"),
        shared("proxyMode.status", "action"),
        shared("proxyMode.set", "action"),
        shared("policies.list", "action"),
        shared("policies.select", "action"),
        detailed("proxyConfig.import", "action", is_pro),
        detailed("proxyConfig.upsert", "action", is_pro),
        detailed("proxyConfig.remove", "action", is_pro),
        detailed("ruleSets.list", "action", is_pro),
        detailed("ruleSets.get", "action", is_pro),
        detailed("ruleSets.upsert", "action", is_pro),
        detailed("ruleSets.remove", "action", is_pro),
        detailed("core.ipc.query", "action", is_pro),
        detailed("core.ipc.command", "action", is_pro),
        detailed("core.ipc.request", "action", is_pro),
        detailed("core.config.get", "action", is_pro),
        detailed("core.config.exportActive", "action", is_pro),
        detailed("core.config.validate", "action", is_pro),
        #[cfg(feature = "tool-node-probe")]
        detailed("core.policy.probe", "action", is_pro),
        feature_required(
            "core.connections.list",
            "action",
            is_pro,
            zero_features,
            &["flow_snapshot"],
        ),
        feature_required(
            "core.connections.detail",
            "action",
            is_pro,
            zero_features,
            &["flow_snapshot"],
        ),
        feature_required(
            "core.flow.close",
            "action",
            is_pro,
            zero_features,
            &["flow_snapshot"],
        ),
    ]
}

fn feature_surface_items(is_pro: bool, zero_features: &[String]) -> Vec<InteractionSurfaceItem> {
    vec![
        shared("coreLifecycle", "feature"),
        shared("systemProxy", "feature"),
        shared("subscriptionSync", "feature"),
        shared("proxyMode", "feature"),
        shared("selfTest", "feature"),
        feature_required(
            "traffic",
            "feature",
            true,
            zero_features,
            &["query", "runtime_snapshot"],
        ),
        feature_required(
            "policySelection",
            "feature",
            true,
            zero_features,
            &["policy_snapshot"],
        ),
        detailed("proxyConfigManagement", "feature", is_pro),
        detailed("routing", "feature", is_pro),
        detailed("ruleSets", "feature", is_pro),
        feature_required(
            "connections",
            "feature",
            is_pro,
            zero_features,
            &["flow_snapshot"],
        ),
        feature_required(
            "dns",
            "feature",
            is_pro,
            zero_features,
            crate::kernel::zero::queries::DNS_CAPABILITY_CANDIDATES,
        ),
        feature_required(
            "tun",
            "feature",
            is_pro,
            zero_features,
            &["tun", "tun-status", "tun-snapshot"],
        ),
        feature_required(
            "systemStack",
            "feature",
            is_pro,
            zero_features,
            &["system-stack", "stack", "stack-status"],
        ),
        feature_required(
            "scripting",
            "feature",
            is_pro,
            zero_features,
            &["scripting", "script"],
        ),
        feature_required("mitm", "feature", is_pro, zero_features, &["mitm"]),
        feature_required("diagnostics", "feature", is_pro, zero_features, &["query"]),
        detailed("rawIpc", "feature", is_pro),
    ]
}

fn shared(key: &str, category: &str) -> InteractionSurfaceItem {
    InteractionSurfaceItem {
        key: key.to_string(),
        category: category.to_string(),
        visible: true,
        operable: true,
        readonly: false,
        reason: None,
    }
}

fn detailed(key: &str, category: &str, is_pro: bool) -> InteractionSurfaceItem {
    InteractionSurfaceItem {
        key: key.to_string(),
        category: category.to_string(),
        visible: is_pro,
        operable: true,
        readonly: false,
        reason: (!is_pro).then(|| "hidden in lite mode".to_string()),
    }
}

fn has_config(key: &str, category: &str, active: bool) -> InteractionSurfaceItem {
    InteractionSurfaceItem {
        key: key.to_string(),
        category: category.to_string(),
        visible: active,
        operable: active,
        readonly: false,
        reason: (!active).then(|| "no active proxy config".to_string()),
    }
}

fn feature_required(
    key: &str,
    category: &str,
    mode_allowed: bool,
    zero_features: &[String],
    required_features: &[&str],
) -> InteractionSurfaceItem {
    let supported = required_features.iter().any(|required| {
        zero_features
            .iter()
            .any(|feature| feature.eq_ignore_ascii_case(required))
    });

    InteractionSurfaceItem {
        key: key.to_string(),
        category: category.to_string(),
        visible: mode_allowed,
        operable: supported,
        readonly: !supported,
        reason: (!supported).then(|| {
            format!(
                "zero capability does not declare any of: {}",
                required_features.join(", ")
            )
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::{
        action_items, endpoints_menu_visible, feature_surface_items, has_declared_endpoints,
        navigation_items,
    };
    use crate::models::capability::InteractionPresentation;

    #[test]
    fn mobile_projection_preserves_management_without_declaring_missing_core_features() {
        assert!(super::full_management_presentation(
            "lite",
            Some(InteractionPresentation::Mobile)
        ));
        if !cfg!(any(target_os = "android", target_os = "ios")) {
            assert!(!super::full_management_presentation(
                "lite",
                Some(InteractionPresentation::Desktop)
            ));
        }
        let features = feature_surface_items(true, &[]);
        assert!(features
            .iter()
            .any(|item| item.key == "dns" && item.visible && !item.operable));
        assert!(features
            .iter()
            .any(|item| item.key == "routing" && item.visible));
    }

    #[test]
    fn both_modes_expose_one_configuration_entry_without_duplicate_subscription_navigation() {
        for pro in [false, true] {
            let items = navigation_items(pro, &[], true, true);
            assert_eq!(
                items
                    .iter()
                    .filter(|item| item.key == "profiles" && item.visible)
                    .count(),
                1
            );
            assert!(!items.iter().any(|item| item.key == "subscriptions"));
        }
    }

    #[test]
    fn layout_hides_details_without_revoking_actions_or_kernel_requirements() {
        for features in [
            vec![],
            vec!["query".into(), "flow_snapshot".into(), "tun".into()],
        ] {
            for (lite, pro) in [
                (
                    action_items(false, &features),
                    action_items(true, &features),
                ),
                (
                    feature_surface_items(false, &features),
                    feature_surface_items(true, &features),
                ),
            ] {
                for (lite, pro) in lite.iter().zip(&pro) {
                    assert_eq!(lite.key, pro.key);
                    assert_eq!(
                        lite.operable, pro.operable,
                        "{} must not depend on layout",
                        lite.key
                    );
                    assert_eq!(lite.readonly, pro.readonly);
                }
            }
        }
        let unsupported = action_items(false, &[]);
        let connections = unsupported
            .iter()
            .find(|item| item.key == "core.connections.list")
            .unwrap();
        assert!(!connections.operable && connections.readonly);
        let profile = unsupported
            .iter()
            .find(|item| item.key == "proxyConfig.upsert")
            .unwrap();
        assert!(!profile.visible && profile.operable);
    }

    #[test]
    fn canonical_zero_snapshot_features_enable_gui_surfaces() {
        let features = vec![
            "runtime_snapshot".to_string(),
            "flow_snapshot".to_string(),
            "policy_snapshot".to_string(),
        ];

        let actions = action_items(true, &features);
        for key in [
            "core.stats",
            "traffic.snapshot",
            "core.connections.list",
            "core.connections.detail",
            "core.flow.close",
        ] {
            assert!(
                actions.iter().any(|item| item.key == key && item.operable),
                "{key} should be enabled by the canonical Zero feature names"
            );
        }

        let surfaces = feature_surface_items(true, &features);
        for key in ["traffic", "policySelection", "connections"] {
            assert!(
                surfaces.iter().any(|item| item.key == key && item.operable),
                "{key} should be enabled by the canonical Zero feature names"
            );
        }
    }
    #[test]
    fn endpoints_navigation_is_hidden_in_lite_but_remains_operable() {
        for has_config in [false, true] {
            for pro in [false, true] {
                let items = navigation_items(pro, &[], has_config, true);
                let endpoint = items.iter().find(|item| item.key == "endpoints").unwrap();
                assert_eq!(endpoint.visible, pro);
                assert!(endpoint.operable);
            }
        }
        let hidden = navigation_items(true, &["ENDPOINTS".into()], true, true);
        let endpoint = hidden.iter().find(|item| item.key == "endpoints").unwrap();
        assert!(!endpoint.visible && endpoint.operable && !endpoint.readonly);
    }

    #[test]
    fn endpoints_navigation_defaults_to_declarations_and_preserves_explicit_choices() {
        let mut ui = crate::models::app_config::AppUiConfig::default();
        for preference in [None, Some(false), Some(true)] {
            ui.endpoints_menu_visible = preference;
            for declared in [false, true] {
                for pro in [false, true] {
                    let items = navigation_items(
                        pro,
                        &ui.hidden_menu_keys,
                        true,
                        endpoints_menu_visible(&ui, declared),
                    );
                    let endpoint = items.iter().find(|item| item.key == "endpoints").unwrap();
                    assert_eq!(endpoint.visible, pro && preference.unwrap_or(declared));
                    assert!(endpoint.operable);
                }
            }
        }
        // Legacy explicit hides remain authoritative even with declarations.
        ui.hidden_menu_keys.push("ENDPOINTS".into());
        for preference in [None, Some(false), Some(true)] {
            ui.endpoints_menu_visible = preference;
            let items = navigation_items(
                true,
                &ui.hidden_menu_keys,
                true,
                endpoints_menu_visible(&ui, true),
            );
            assert!(
                !items
                    .iter()
                    .find(|item| item.key == "endpoints")
                    .unwrap()
                    .visible
            );
        }
    }

    #[test]
    fn endpoint_menu_detection_includes_generic_and_disabled_declarations() {
        use serde_json::json;
        for source in [
            json!({"endpoints":[{"tag":"mesh", "enabled":false, "protocol":{"type":"future_mesh"}}]}),
            json!({"inbounds":[{"tag":"wg", "protocol":{"type":"wireguard"}}]}),
            json!({"outbounds":[{"tag":"wg", "protocol":{"type":"wireguard"}}]}),
        ] {
            assert!(has_declared_endpoints(&source));
        }
        for source in [
            json!({}),
            json!({"endpoints":[]}),
            json!({"endpoints":[null]}),
            json!({"outbounds":[{"protocol":{"type":"shadowsocks"}}]}),
        ] {
            assert!(!has_declared_endpoints(&source));
        }
    }

    #[test]
    fn plugins_navigation_is_shared_and_respects_menu_visibility() {
        for pro in [false, true] {
            let items = navigation_items(pro, &[], false, false);
            let plugin = items.iter().find(|item| item.key == "plugins").unwrap();
            assert!(plugin.visible && plugin.operable);
            let hidden = navigation_items(pro, &["plugins".into()], false, false);
            let plugin = hidden.iter().find(|item| item.key == "plugins").unwrap();
            assert!(!plugin.visible && plugin.operable);
        }
    }
}
