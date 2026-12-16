use super::{publish_selection, ApplyOutcome};
use crate::configuration::runtime_apply::{ApplyStatus::*, ApplyTrigger};

#[test]
fn active_event_bridge() {
    let target = Some("fixture");
    let offline = ApplyOutcome::not_submitted(
        ApplyTrigger::SwitchConfig,
        target.map(str::to_owned),
        "saved",
    );
    let online = ApplyOutcome {
        status: Succeeded,
        core_instance_id: Some("instance".into()),
        config_revision: Some("7".into()),
        message: None,
        ..offline.clone()
    };
    let check = |name: &str, receipt: &ApplyOutcome, id, revision, expected: bool| {
        let mut events = Vec::new();
        let mut refreshed = false;
        publish_selection(
            receipt,
            id,
            revision,
            |event, payload| events.push((event, payload)),
            || refreshed = true,
        );
        assert!(refreshed, "{name}");
        // Pass only fixture events to the JS bridge regression.
        let trace = serde_json::json!({"name": name, "events": events, "expected": expected});
        println!("active-bridge:{trace}");
        assert_eq!(events.len(), usize::from(expected), "{name}");
        if expected {
            assert_eq!(events[0], ("proxy-configs:updated", "active"));
        }
    };
    check("online", &online, target, Some(7), true);
    check("desktop", &online, target, None, true);
    check("offline", &offline, target, Some(7), true);
    let mut clear = offline.clone();
    clear.profile_id = None;
    check("clear", &clear, None, None, true);
    check("guarded clear", &clear, None, Some(7), false);
    check("zero guard", &offline, target, Some(0), false);
    let mut blank = offline.clone();
    blank.profile_id = Some(" ".into());
    check("blank target", &blank, Some(" "), None, false);
    check("missing target", &clear, target, None, false);
    check("wrong target", &online, Some("other"), None, false);
    check("wrong revision", &online, target, Some(8), false);
    for status in [Failed, Unknown, InProgress] {
        for base in [&offline, &online] {
            let mut receipt = base.clone();
            receipt.status = status;
            check(&format!("{status:?}"), &receipt, target, None, false);
        }
    }
    for base in [&online, &offline] {
        let mut receipt = base.clone();
        receipt.trigger = ApplyTrigger::Startup;
        check("wrong trigger", &receipt, target, None, false);
    }
    for revision in [None, Some("0"), Some("07"), Some("9007199254740992")] {
        let mut receipt = online.clone();
        receipt.config_revision = revision.map(str::to_owned);
        check("invalid revision", &receipt, target, None, false);
    }
    for instance in [None, Some(" ")] {
        let mut receipt = online.clone();
        receipt.core_instance_id = instance.map(str::to_owned);
        check("invalid instance", &receipt, target, None, false);
    }
    let mut receipt = offline.clone();
    receipt.config_revision = online.config_revision.clone();
    check("offline revision", &receipt, target, None, false);
    receipt.config_revision = None;
    receipt.core_instance_id = online.core_instance_id;
    check("offline instance", &receipt, target, None, false);
}
