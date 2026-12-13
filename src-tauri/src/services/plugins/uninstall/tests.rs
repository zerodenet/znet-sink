use super::*;
use crate::models::proxy_config::ProxyConfig;
use serde_json::json;

const PLUGIN: &str = "org.example.plugin";
const OP: &str = "0123456789abcdef0123456789abcdef";

#[test]
fn uninstall_preview_and_execution_preserve_configurations_and_subscriptions_on_reopen() {
    for active in [false, true] {
        let (dir, host, _) = super::super::tests::setup(false);
        let state = AppState::open_in_dir(dir.path()).unwrap();
        for managed in [false, true] {
            let mut config: ProxyConfig = serde_json::from_value(json!({
                "id": if managed { "managed-fixture" } else { "ordinary-fixture" },
                "name": "Synthetic preserved configuration", "createdAtUnixMs":1, "updatedAtUnixMs":1,
                "content":{"outbounds":[{"tag":"direct","protocol":{"type":"direct"}}]},
                "subscription":{"url":"https://fixture.invalid/source","enabled":true},
                "managedSource": if managed { json!({"pluginId":PLUGIN,"providerId":"identity",
                    "remoteSubscriptionId":"synthetic-source"}) } else { json!(null) }
            })).unwrap();
            state
                .db()
                .upsert_proxy_config(&mut config, None, active && managed)
                .unwrap();
        }
        state.sync_memory_from_db().unwrap();
        let before = state.get_proxy_configs().unwrap();
        let selection = state.get_app_config().unwrap().active_proxy_config_id;
        host.rescan(state.capabilities(), &host.store().unwrap())
            .unwrap();
        let preview = host.uninstall_preview(&state, PLUGIN).unwrap();
        assert!(preview.can_execute, "{:?}", preview.blocked_reasons);
        assert!(preview
            .resources
            .iter()
            .all(|r| !matches!(r.kind.as_str(), "profile" | "subscription" | "rule_set")));
        let outcome = host
            .uninstall_execute(&state, &preview.plan_id, OP, true)
            .unwrap();
        assert_eq!(outcome.state, "completed");
        assert!(outcome.items.iter().all(|item| item.state == "completed"));
        let reopened = AppState::open_in_dir(dir.path()).unwrap();
        assert_eq!(
            serde_json::to_value(reopened.get_proxy_configs().unwrap()).unwrap(),
            serde_json::to_value(before).unwrap()
        );
        assert_eq!(
            reopened.get_app_config().unwrap().active_proxy_config_id,
            selection
        );
        assert_eq!(host.uninstall_status(OP).unwrap().state, "completed");
    }
}

#[test]
fn uninstall_execution_requires_confirmation_and_original_fixed_plan() {
    let (dir, host, _) = super::super::tests::setup(false);
    let state = AppState::open_in_dir(dir.path()).unwrap();
    host.rescan(state.capabilities(), &host.store().unwrap())
        .unwrap();
    let preview = host.uninstall_preview(&state, PLUGIN).unwrap();
    assert!(host
        .uninstall_execute(&state, &preview.plan_id, OP, false)
        .is_err());
    assert!(host
        .store()
        .unwrap()
        .current(
            &host
                .state
                .lock()
                .unwrap()
                .directory
                .as_ref()
                .unwrap()
                .find(PLUGIN)
                .unwrap()
        )
        .is_ok());
    host.uninstall_discard(&preview.plan_id).unwrap();
    assert!(host
        .uninstall_execute(&state, &preview.plan_id, OP, true)
        .is_err());
}
