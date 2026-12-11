use std::sync::Mutex;
use znet_sink_plugin_sdk::{
    Budget, Call, Capability, Client, ManagedSubscriptionUsage, Method, PluginWidgetAction,
    PluginWidgetData, PluginWidgetMetric, PluginWidgetProgress, PluginWidgetRow, PluginWidgetTone,
    Reply, Request, Transport, SDK_VERSION,
};

#[test]
fn scopes_and_budgets_fail_closed() {
    let valid = Call {
        version: SDK_VERSION,
        request: Request {
            capability: Capability::BrowserOpen,
            scope: "https://example.com".into(),
        },
        method: Method::BrowserOpen,
        budget: Budget::default(),
        arguments: serde_json::json!({"url":"https://example.com/account"}),
    };
    assert!(valid.validate());
    assert!(!Call {
        request: Request {
            capability: Capability::BrowserOpen,
            scope: "https://example.com/path".into()
        },
        ..valid.clone()
    }
    .validate());
    assert!(Request {
        capability: Capability::NetworkConfiguredRequest,
        scope: "provider_origin".into(),
    }
    .capability
    .accepts_scope("provider_origin"));
    assert!(!Capability::NetworkConfiguredRequest.accepts_scope("https://example.com"));
    assert!(Capability::SubscriptionsManage.accepts_scope("self"));
    assert!(!Call {
        budget: Budget {
            timeout_ms: 0,
            ..Budget::default()
        },
        ..valid.clone()
    }
    .validate());
    assert!(!Call {
        version: SDK_VERSION + 1,
        ..valid
    }
    .validate());
}

#[derive(Default)]
struct Capture(Mutex<Vec<Call>>);
impl Transport for Capture {
    type Error = ();
    fn send(&self, call: Call) -> Result<Reply, Self::Error> {
        self.0.lock().unwrap().push(call);
        Ok(Reply::success(serde_json::Value::Bool(true)))
    }
}

#[test]
fn typed_client_constructs_capability_requests() {
    let client = Client::new(Capture::default());
    let reply = client.storage_put("state", "session", "b3BhcXVl").unwrap();
    assert!(reply.ok);
    let calls = client.transport().0.lock().unwrap();
    assert_eq!(calls[0].request.capability, Capability::StorageWrite);
    assert_eq!(calls[0].request.scope, "self");
    assert_eq!(calls[0].method, Method::StoragePut);
}

#[test]
fn typed_client_constructs_plugin_log_request() {
    let client = Client::new(Capture::default());
    client
        .log("info", "ready", serde_json::json!({"phase":"startup"}))
        .unwrap();
    let calls = client.transport().0.lock().unwrap();
    assert_eq!(calls[0].request.capability, Capability::LogsWrite);
    assert_eq!(calls[0].request.scope, "self");
    assert_eq!(calls[0].method, Method::LogWrite);
    assert_eq!(calls[0].arguments["message"], "ready");
}

#[test]
fn typed_client_constructs_managed_subscription_metadata_request() {
    let client = Client::new(Capture::default());
    client
        .update_subscription_metadata(
            "https://example.com",
            "1",
            ManagedSubscriptionUsage {
                used_bytes: 123,
                total_bytes: 1000,
                expire_at_unix_ms: 1_800_000_000_000,
            },
        )
        .unwrap();
    let calls = client.transport().0.lock().unwrap();
    assert_eq!(calls[0].request.capability, Capability::SubscriptionsManage);
    assert_eq!(calls[0].request.scope, "self");
    assert_eq!(calls[0].method, Method::SubscriptionMetadataUpdate);
    assert_eq!(calls[0].arguments["usage"]["usedBytes"], 123);
    assert_eq!(
        Method::SubscriptionMetadataUpdate.capability(),
        Capability::SubscriptionsManage
    );
}

#[test]
fn typed_client_constructs_revision_checked_sync_completion() {
    let client = Client::new(Capture::default());
    client
        .complete_subscription_sync("https://example.com", "1", "rev-2")
        .unwrap();
    let calls = client.transport().0.lock().unwrap();
    assert_eq!(calls[0].request.capability, Capability::SubscriptionsManage);
    assert_eq!(calls[0].request.scope, "self");
    assert_eq!(calls[0].method, Method::SubscriptionSyncComplete);
    assert_eq!(calls[0].arguments["revision"], "rev-2");
    assert!(calls[0].arguments.get("lastSyncAtUnixMs").is_none());
}

#[test]
fn typed_client_constructs_runtime_status_read_request() {
    assert!(Capability::RuntimeStatusRead.accepts_scope("self"));
    assert!(!Capability::RuntimeStatusRead.accepts_scope("all"));
    assert_eq!(
        Method::RuntimeStatusRead.capability(),
        Capability::RuntimeStatusRead
    );
    let client = Client::new(Capture::default());
    client.read_runtime_status().unwrap();
    let calls = client.transport().0.lock().unwrap();
    assert_eq!(calls[0].request.capability, Capability::RuntimeStatusRead);
    assert_eq!(calls[0].request.scope, "self");
    assert_eq!(calls[0].method, Method::RuntimeStatusRead);
}

#[test]
fn plugin_widget_data_validates_and_clamps_bounds() {
    let valid = PluginWidgetData {
        title: "  订阅流量概览\n".into(),
        subtitle: Some("主账号".into()),
        status_label: Some("正常".into()),
        status_tone: Some(PluginWidgetTone::Success),
        metrics: vec![PluginWidgetMetric {
            label: "剩余".into(),
            value: "120 GB".into(),
            tone: Some(PluginWidgetTone::Success),
        }],
        progress: Some(PluginWidgetProgress {
            label: Some("已用额度".into()),
            percent: 132.5,
            detail: Some("80 / 200 GB".into()),
            tone: None,
        }),
        rows: vec![PluginWidgetRow {
            label: "到期时间".into(),
            value: "2027-01-01".into(),
            tone: None,
        }],
        updated_at_unix_ms: Some(1_800_000_000_000),
        action: Some(PluginWidgetAction {
            label: "管理".into(),
            page_id: "connect".into(),
            route: "subscriptions".into(),
            reference: Some("sub-1".into()),
        }),
    }
    .validate_and_clamp()
    .expect("valid widget payload should pass");
    assert_eq!(valid.title, "订阅流量概览");
    assert_eq!(valid.progress.unwrap().percent, 100.0);

    let bad_action = PluginWidgetData {
        title: "Bad".into(),
        subtitle: None,
        status_label: None,
        status_tone: None,
        metrics: Vec::new(),
        progress: None,
        rows: Vec::new(),
        updated_at_unix_ms: None,
        action: Some(PluginWidgetAction {
            label: "打开".into(),
            page_id: "../escape".into(),
            route: "home".into(),
            reference: None,
        }),
    };
    assert!(bad_action.validate_and_clamp().is_err());

    let too_many_rows = PluginWidgetData {
        title: "Too many".into(),
        subtitle: None,
        status_label: None,
        status_tone: None,
        metrics: Vec::new(),
        progress: None,
        rows: (0..9)
            .map(|idx| PluginWidgetRow {
                label: format!("Row {idx}"),
                value: "v".into(),
                tone: None,
            })
            .collect(),
        updated_at_unix_ms: None,
        action: None,
    };
    assert!(too_many_rows.validate_and_clamp().is_err());
}
