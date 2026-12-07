use super::{AppConfig, Edits};
use serde_json::{json, Value};

fn normalize_migrated_edit(key: String, value: Value) -> Option<(String, Value)> {
    match key.as_str() {
        "localProxy.host" => {
            let raw = value.as_str()?;
            let normalized = crate::services::app_config::validate_local_proxy_host(raw).ok()?;
            Some((key, json!(normalized)))
        }
        "localProxy.port" => {
            let port = value.as_u64().and_then(|port| u16::try_from(port).ok())?;
            crate::services::app_config::validate_port(port, "localProxy.port").ok()?;
            Some((key, json!(port)))
        }
        _ => Some((key, value)),
    }
}

/// Promote the active profile's old network settings once, without choosing
/// conflicting values from inactive profiles. Keep old records for recovery;
/// resolve() retains profile-owned endpoint and route rule preferences.
pub(crate) fn migrate_legacy(app: &mut AppConfig, id: Option<&str>) -> bool {
    let mut migrated = false;
    if app.client_edits.is_none() {
        let edits = id
            .and_then(|id| app.profile_edits.get(id))
            .cloned()
            .unwrap_or_default();
        app.client_edits = Some(
            edits
                .into_iter()
                .filter(|(key, _)| !super::profile_scoped(key))
                .filter_map(|(key, value)| normalize_migrated_edit(key, value))
                .collect(),
        );
        migrated = true;
    }
    if app.overrides != Default::default() {
        let flags = app.overrides.clone();
        let mut values = Edits::new();
        if flags.listener {
            match crate::services::app_config::validate_local_proxy_host(&app.local_proxy.host) {
                Ok(host) => {
                    app.local_proxy.host = host.clone();
                    values.insert("localProxy.host".into(), json!(host));
                }
                Err(_) => {
                    app.local_proxy.host = "127.0.0.1".to_string();
                }
            }
            if crate::services::app_config::validate_port(app.local_proxy.port, "localProxy.port")
                .is_ok()
            {
                values.insert("localProxy.port".into(), json!(app.local_proxy.port));
            }
        }
        if flags.url_test {
            values.insert("urlTest.url".into(), json!(app.url_test.url));
            values.insert(
                "urlTest.toleranceMs".into(),
                json!(app.url_test.tolerance_ms),
            );
        }
        if flags.dns {
            values.insert("dns".into(), json!(app.dns));
        }
        if flags.bypass {
            if let Some(bypass) = &app.bypass {
                values.insert("bypass".into(), json!(bypass));
            }
        }
        if flags.rules {
            values.insert(
                "routing.injectCommonRules".into(),
                json!(app.routing.inject_common_rules),
            );
        }
        if flags.tun {
            if let Value::Object(tun) = json!(app.tun) {
                for (field, value) in tun {
                    if matches!(
                        field.as_str(),
                        "name"
                            | "tag"
                            | "addr"
                            | "secondaryAddr"
                            | "mtu"
                            | "includeCidrs"
                            | "excludeCidrs"
                            | "dualStack"
                            | "dnsHijack"
                            | "autoRoute"
                            | "strictRoute"
                    ) {
                        values.insert(format!("tun.{field}"), value);
                    }
                }
            }
        }
        let edits = app.client_edits.as_mut().unwrap();
        for (key, value) in values {
            edits.entry(key).or_insert(value);
        }
        app.overrides = Default::default();
        migrated = true;
    }
    let sanitized_host =
        crate::services::app_config::validate_local_proxy_host(&app.local_proxy.host)
            .unwrap_or_else(|_| "127.0.0.1".to_string());
    if app.local_proxy.host != sanitized_host {
        app.local_proxy.host = sanitized_host;
        migrated = true;
    }
    migrated
}
