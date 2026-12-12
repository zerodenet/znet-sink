use gui_lib::models::app_config::{AppConfig, AppConfigPatch};

#[test]
fn default_app_config_is_v2_schema() {
    let config = AppConfig::default();

    assert_eq!(config.schema_version, 2);
    assert!(config.active_proxy_config_id.is_none());
    assert_eq!(config.core.kernel, "zero");
    assert!(config.startup.auto_connect);
    assert!(config.startup.auto_start);
    assert_eq!(config.logs.level, "info");
    assert!(!config.ui.sidebar_collapsed);
    assert_eq!(config.ui.hidden_menu_keys, vec!["debug".to_string()]);
    assert!(config.ui.default_route.is_none());
    assert_eq!(config.ui.endpoints_menu_visible, None);
    assert_eq!(config.system_proxy.local_proxy.host, "127.0.0.1");
    assert_eq!(config.system_proxy.local_proxy.port, 7890);
    assert!(config.system_proxy.cleanup_proxy_on_exit);
}

#[test]
fn endpoint_menu_preference_survives_reload() {
    let base = AppConfig::default();
    assert_eq!(base.ui.endpoints_menu_visible, None);
    for visible in [false, true] {
        let mut config = base.clone();
        config.ui.endpoints_menu_visible = Some(visible);
        let saved = serde_json::to_value(config).unwrap();
        let reloaded: AppConfig = serde_json::from_value(saved).unwrap();
        assert_eq!(reloaded.ui.endpoints_menu_visible, Some(visible));
        let patch: AppConfigPatch =
            serde_json::from_value(serde_json::json!({"ui":{"endpointsMenuVisible":visible}}))
                .unwrap();
        assert_eq!(
            patch.ui.unwrap().endpoints_menu_visible,
            Some(Some(visible))
        );
    }
}
