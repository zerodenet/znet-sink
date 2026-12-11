use serde_json::{json, Value};
use crate::errors::{AppError, AppResult};
use super::normalize_outbound_ref;

pub(super) struct ConvertedClashProxy {
    pub(super) tag: String,
    pub(super) outbound: Value,
    pub(super) dialer_proxy: Option<String>,
}

pub(super) fn prune_empty_clash_groups(
    outbound_groups: &mut Vec<Value>,
    base_outbound_tags: &std::collections::BTreeSet<String>,
    known_tags: &mut std::collections::BTreeSet<String>,
) {
    loop {
        let mut valid_tags = base_outbound_tags.clone();
        for group in outbound_groups.iter() {
            if let Some(tag) = group.get("tag").and_then(Value::as_str) {
                valid_tags.insert(tag.to_string());
            }
        }
        let mut removed_any = false;
        outbound_groups.retain_mut(|group| {
            let Some(obj) = group.as_object_mut() else {
                return false;
            };
            let members_key = if obj.contains_key("proxies") {
                "proxies"
            } else {
                "outbounds"
            };
            let remaining =
                if let Some(members) = obj.get_mut(members_key).and_then(Value::as_array_mut) {
                    members.retain(|member| {
                        member.as_str().is_some_and(|tag| {
                            tag == "direct" || tag == "block" || valid_tags.contains(tag)
                        })
                    });
                    members.len()
                } else {
                    0
                };
            if remaining == 0 {
                removed_any = true;
                false
            } else {
                true
            }
        });
        if !removed_any {
            *known_tags = valid_tags;
            break;
        }
    }
}

pub(super) fn apply_dialer_proxy_chains(
    mut proxies: Vec<ConvertedClashProxy>,
    outbound_groups: &mut Vec<Value>,
    known_tags: &mut std::collections::BTreeSet<String>,
    skipped_outbound_tags: &std::collections::BTreeSet<String>,
) -> AppResult<(Vec<Value>, std::collections::BTreeSet<String>)> {
    let mut dropped_relay_tags = std::collections::BTreeSet::<String>::new();

    // Iteratively validate relay chains until a fixed point is reached.
    // A node whose `dialer-proxy` / `detour` fails validation is NEVER emitted as
    // a bare direct landing outbound — it is removed from the output pool and all
    // group references to it are scrubbed (rejecting the update if any group
    // becomes empty, loses its explicit default, or leaves 0 usable nodes).
    let resolved_relays: std::collections::BTreeMap<String, String> = loop {
        let mut active_proxy_tags = std::collections::BTreeSet::new();
        for proxy in &proxies {
            active_proxy_tags.insert(proxy.tag.clone());
        }

        let mut group_types = std::collections::BTreeMap::<String, String>::new();
        for group in outbound_groups.iter() {
            if let (Some(tag), Some(kind)) = (
                group.get("tag").and_then(Value::as_str),
                group.get("type").and_then(Value::as_str),
            ) {
                group_types.insert(tag.to_string(), kind.to_string());
            }
        }

        let mut valid_targets = active_proxy_tags.clone();
        valid_targets.extend(group_types.keys().cloned());

        let mut tentative_relays = std::collections::BTreeMap::<String, String>::new();
        let mut invalid_this_round: Vec<(String, String, &'static str)> = Vec::new();

        for proxy in &proxies {
            let Some(raw_transit) = proxy.dialer_proxy.as_deref() else {
                continue;
            };
            let trimmed_transit = raw_transit.trim();
            if trimmed_transit.is_empty() {
                continue;
            }
            let is_exact_skipped = skipped_outbound_tags.contains(trimmed_transit);
            let is_active_target = valid_targets.contains(trimmed_transit);
            let is_ci_skipped = !is_active_target
                && skipped_outbound_tags
                    .iter()
                    .any(|tag| tag.eq_ignore_ascii_case(trimmed_transit));
            if is_exact_skipped || is_ci_skipped {
                invalid_this_round.push((
                    proxy.tag.clone(),
                    trimmed_transit.to_string(),
                    "dialer-proxy target is skipped or unavailable",
                ));
                continue;
            }
            let has_ci_user_target = !is_active_target
                && (valid_targets
                    .iter()
                    .any(|tag| tag.eq_ignore_ascii_case(trimmed_transit))
                    || dropped_relay_tags
                        .iter()
                        .any(|tag| tag.eq_ignore_ascii_case(trimmed_transit)));
            if has_ci_user_target {
                invalid_this_round.push((
                    proxy.tag.clone(),
                    trimmed_transit.to_string(),
                    "dialer-proxy target not found",
                ));
                continue;
            }
            if !is_active_target
                && (trimmed_transit.eq_ignore_ascii_case("direct")
                    || trimmed_transit.eq_ignore_ascii_case("pass"))
            {
                continue;
            }
            if !is_active_target
                && (trimmed_transit.eq_ignore_ascii_case("reject")
                    || trimmed_transit.eq_ignore_ascii_case("block"))
            {
                invalid_this_round.push((
                    proxy.tag.clone(),
                    trimmed_transit.to_string(),
                    "cannot chain through block/reject",
                ));
                continue;
            }
            let Some(transit_tag) = normalize_outbound_ref_with_skipped(
                trimmed_transit,
                &valid_targets,
                skipped_outbound_tags,
            ) else {
                invalid_this_round.push((
                    proxy.tag.clone(),
                    trimmed_transit.to_string(),
                    "dialer-proxy target not found",
                ));
                continue;
            };
            if transit_tag == proxy.tag {
                invalid_this_round.push((
                    proxy.tag.clone(),
                    transit_tag,
                    "self-referencing dialer-proxy",
                ));
                continue;
            }
            if group_types.contains_key(&proxy.tag) {
                invalid_this_round.push((
                    proxy.tag.clone(),
                    transit_tag,
                    "node tag collides with an existing proxy group",
                ));
                continue;
            }
            if group_types.get(&transit_tag).map(String::as_str) == Some("fallback") {
                invalid_this_round.push((
                    proxy.tag.clone(),
                    transit_tag,
                    "fallback group cannot be used as a Zero relay hop",
                ));
                continue;
            }
            tentative_relays.insert(proxy.tag.clone(), transit_tag);
        }

        for (node_tag, transit_tag) in &tentative_relays {
            if would_create_relay_or_group_cycle(
                node_tag,
                transit_tag,
                outbound_groups,
                &tentative_relays,
            ) {
                invalid_this_round.push((
                    node_tag.clone(),
                    transit_tag.clone(),
                    "dialer-proxy introduces a group or relay reference cycle",
                ));
            }
        }

        if invalid_this_round.is_empty() {
            break tentative_relays;
        }

        let mut failed_set = std::collections::BTreeSet::new();
        for (node_tag, transit_tag, reason) in invalid_this_round {
            if failed_set.insert(node_tag.clone()) {
                warn_skipped_dialer_proxy(&node_tag, &transit_tag, reason);
                dropped_relay_tags.insert(node_tag);
            }
        }
        proxies.retain(|proxy| !failed_set.contains(&proxy.tag));

        // Clean all proxy groups referencing dropped relay nodes; fail closed if any
        // group becomes empty or loses its explicit default outbound.
        for group in outbound_groups.iter_mut() {
            let Some(obj) = group.as_object_mut() else {
                continue;
            };
            let group_tag = obj
                .get("tag")
                .and_then(Value::as_str)
                .unwrap_or("<unnamed>")
                .to_string();
            if let Some(default_tag) = obj.get("default").and_then(Value::as_str) {
                if failed_set.contains(default_tag) {
                    return Err(AppError::invalid_argument(format!(
                        "代理组 '{group_tag}' 的默认出口指向校验失败的中转节点 '{default_tag}'，已拒绝更新并保留旧配置"
                    )));
                }
            }
            let members_key = if obj.contains_key("proxies") {
                "proxies"
            } else {
                "outbounds"
            };
            if let Some(members) = obj.get_mut(members_key).and_then(Value::as_array_mut) {
                let before = members.len();
                members
                    .retain(|member| member.as_str().is_none_or(|tag| !failed_set.contains(tag)));
                if before > 0 && members.is_empty() {
                    return Err(AppError::invalid_argument(format!(
                        "代理组 '{group_tag}' 在移除校验失败的中转节点后为空，已拒绝更新并保留旧配置"
                    )));
                }
            }
        }
    };

    for dropped in &dropped_relay_tags {
        known_tags.remove(dropped);
    }

    if !dropped_relay_tags.is_empty() && proxies.is_empty() {
        return Err(AppError::invalid_argument(
            "移除校验失败的中转节点后订阅无可用代理节点，已拒绝更新并保留旧配置",
        ));
    }

    let mut outbounds = Vec::with_capacity(proxies.len() + 2);
    outbounds.push(json!({ "tag": "direct", "protocol": { "type": "direct" } }));
    outbounds.push(json!({ "tag": "block", "protocol": { "type": "block" } }));

    let mut used_tags = known_tags.clone();
    used_tags.insert("direct".to_string());
    used_tags.insert("block".to_string());

    for mut proxy in proxies {
        let Some(transit_tag) = resolved_relays.get(&proxy.tag) else {
            outbounds.push(proxy.outbound);
            continue;
        };
        let landing_tag = allocate_landing_leaf_tag(&proxy.tag, &mut used_tags);
        if let Some(obj) = proxy.outbound.as_object_mut() {
            obj.insert("tag".to_string(), Value::String(landing_tag.clone()));
        }
        outbounds.push(proxy.outbound);
        outbound_groups.push(json!({
            "tag": proxy.tag,
            "type": "relay",
            "proxies": [transit_tag, landing_tag],
        }));
    }

    Ok((outbounds, dropped_relay_tags))
}

fn allocate_landing_leaf_tag(
    base: &str,
    used_tags: &mut std::collections::BTreeSet<String>,
) -> String {
    let first = format!("{base}__landing");
    if used_tags.insert(first.clone()) {
        return first;
    }
    let mut suffix = 2usize;
    loop {
        let candidate = format!("{base}__landing_{suffix}");
        if used_tags.insert(candidate.clone()) {
            return candidate;
        }
        suffix += 1;
    }
}

fn would_create_relay_or_group_cycle(
    new_group_tag: &str,
    transit_tag: &str,
    outbound_groups: &[Value],
    tentative_relays: &std::collections::BTreeMap<String, String>,
) -> bool {
    let mut adjacency = std::collections::HashMap::<&str, Vec<&str>>::new();
    for group in outbound_groups {
        let Some(tag) = group.get("tag").and_then(Value::as_str) else {
            continue;
        };
        let members = group
            .get("proxies")
            .or_else(|| group.get("outbounds"))
            .and_then(Value::as_array)
            .map(|arr| arr.iter().filter_map(Value::as_str).collect::<Vec<_>>())
            .unwrap_or_default();
        adjacency.insert(tag, members);
    }
    for (relay_tag, hop) in tentative_relays {
        adjacency
            .entry(relay_tag.as_str())
            .or_default()
            .push(hop.as_str());
    }

    let mut stack = vec![transit_tag];
    let mut visited = std::collections::HashSet::new();
    while let Some(current) = stack.pop() {
        if current == new_group_tag {
            return true;
        }
        if !visited.insert(current) {
            continue;
        }
        if let Some(neighbors) = adjacency.get(current) {
            for &next in neighbors {
                stack.push(next);
            }
        }
    }
    false
}

fn warn_skipped_dialer_proxy(node_tag: &str, dialer_proxy: &str, reason: &str) {
    crate::services::file_logger::emit(
        "warn",
        "subscription",
        "subscription.dialer_proxy.skipped",
        Some(json!({
            "nodeTag": node_tag,
            "dialerProxy": dialer_proxy,
            "reason": reason,
        })),
    );
}

fn normalize_outbound_ref_with_skipped(
    tag: &str,
    known_tags: &std::collections::BTreeSet<String>,
    skipped_outbound_tags: &std::collections::BTreeSet<String>,
) -> Option<String> {
    let trimmed = tag.trim();
    if trimmed.is_empty() || skipped_outbound_tags.contains(trimmed) {
        return None;
    }
    if known_tags.contains(trimmed) {
        return Some(trimmed.to_string());
    }
    if skipped_outbound_tags
        .iter()
        .any(|skipped| skipped.eq_ignore_ascii_case(trimmed))
        || known_tags.iter().any(|known| {
            known != "direct" && known != "block" && known.eq_ignore_ascii_case(trimmed)
        })
    {
        return None;
    }

    match trimmed.to_ascii_uppercase().as_str() {
        "DIRECT" | "PASS" => Some("direct".to_string()),
        "REJECT" => Some("block".to_string()),
        other => {
            crate::services::file_logger::emit(
                "warn",
                "subscription",
                &format!("drop unknown outbound ref: {other}"),
                None,
            );
            None
        }
    }
}

pub(super) fn fold_ws_max_early_data(path: &str, max_early_data: u64) -> String {
    if ws_path_has_ed_param(path) {
        return path.to_string();
    }
    if !path.contains('?') {
        format!("{path}?ed={max_early_data}")
    } else if path.ends_with('?') || path.ends_with('&') {
        format!("{path}ed={max_early_data}")
    } else {
        format!("{path}&ed={max_early_data}")
    }
}

fn ws_path_has_ed_param(path: &str) -> bool {
    let Some((_, query)) = path.split_once('?') else {
        return false;
    };
    query.split('&').any(|pair| {
        let key = pair.split_once('=').map(|(k, _)| k).unwrap_or(pair);
        key.eq_ignore_ascii_case("ed")
    })
}

pub(super) fn is_reserved_ws_header(header_lower: &str) -> bool {
    matches!(
        header_lower,
        "host"
            | "connection"
            | "upgrade"
            | "sec-websocket-key"
            | "sec-websocket-version"
            | "sec-websocket-protocol"
            | "sec-websocket-extensions"
            | "sec-websocket-accept"
    )
}

pub(super) fn is_valid_grpc_authority(value: &str) -> bool {
    !value.is_empty()
        && !value
            .bytes()
            .any(|b| b <= 32 || b >= 127 || b"/?#@".contains(&b))
}
