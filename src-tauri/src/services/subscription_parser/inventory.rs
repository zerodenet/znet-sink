//! Remote-only admission. A partial inventory is data for selection, never a
//! replacement for a validated routing snapshot. No downloads or cache writes.
use super::*;
use crate::models::proxy_config::{
    GroupBinding, NodeDisposition, NodeIssue, NodeIssues, NodeProtocol, NodeReason, NodeSource,
};
use crate::services::proxy_config::subscription_options as options;
use providers::{provider_error, ClashProxyProvider};
use std::collections::BTreeMap;

type Inventory = (ParsedSubscriptionConfig, Option<AppError>);

fn diagnostic(kind: MainFailure) -> AppError {
    super::super::proxy_config::main_failure(AppError::invalid_argument(CLASH), kind)
}

fn declarations(
    root: &mut Value,
    warning: &mut Option<AppError>,
) -> Vec<(usize, ClashProxyProvider)> {
    let Some(table) = root.get_mut("proxy-providers") else {
        return Vec::new();
    };
    let Some(table) = table.as_object_mut() else {
        warning.get_or_insert(provider_error(MainFailure::ProviderTable, None));
        return Vec::new();
    };
    if table.len() > providers::MAX_CLASH_PROXY_PROVIDERS {
        warning.get_or_insert(provider_error(MainFailure::ProviderLimit, None));
        return Vec::new();
    }
    table
        .iter_mut()
        .enumerate()
        .filter_map(|(i, (name, raw))| {
            let index = i + 1;
            match providers::inventory_declaration(name, raw, index) {
                Ok(p) => Some((index, p)),
                Err(error) => {
                    warning.get_or_insert(error);
                    None
                }
            }
        })
        .collect()
}

pub(crate) fn remote_provider_requests(
    text: &str,
    format: SubscriptionFormat,
    inline: &mut Option<(Value, bool)>,
) -> AppResult<Vec<(String, String)>> {
    *inline = None;
    let Some((mut root, _)) = clash_source(text, format, ClashScan::Discover(inline))? else {
        return Ok(Vec::new());
    };
    Ok(declarations(&mut root, &mut None)
        .into_iter()
        .filter(|(_, p)| p.inline_payload.is_none())
        .map(|(_, p)| (p.name, p.url))
        .collect())
}

/// Some(issue) plus the _blocked_source key means inventory only. An issue
/// without that key is an advisory about unrelated rejected leaf entries.
/// Neither case is a claim that the host has saved or applied the profile.
pub(crate) fn parse_remote_inventory(
    text: &str,
    format: SubscriptionFormat,
    preserve_rules: bool,
    bodies: Vec<(String, String)>,
) -> AppResult<Inventory> {
    parse_remote_inventory_diagnosed(text, format, preserve_rules, bodies, &mut None)
}

/// Only an identical, already admitted body may reuse the non-Clash dispatcher.
/// Still perform full conversion and leaf validation; never pin a new body.
pub(crate) fn parse_negotiated_inventory(
    text: &str,
    inline: Option<(Value, bool)>,
    preserve_rules: bool,
    unchanged: Option<ParsedSource>,
    source: &mut Option<ParsedSource>,
) -> AppResult<Inventory> {
    if unchanged.is_some_and(|s| s.parsed_format != ParsedFormat::ClashYaml) {
        *source = None;
        return other_inventory(
            normalized_text(text),
            SubscriptionFormat::Auto,
            preserve_rules,
            source,
        );
    }
    if let Some((root, wrapped)) = inline {
        *source = Some(branch(ParsedFormat::ClashYaml, wrapped));
        return clash_inventory(root, preserve_rules, Vec::new());
    }
    parse_remote_inventory_diagnosed(
        text,
        SubscriptionFormat::Auto,
        preserve_rules,
        Vec::new(),
        source,
    )
}

pub(crate) fn parse_remote_inventory_diagnosed(
    text: &str,
    format: SubscriptionFormat,
    preserve_rules: bool,
    bodies: Vec<(String, String)>,
    source: &mut Option<ParsedSource>,
) -> AppResult<Inventory> {
    *source = None;
    if let Some((root, wrapped)) = clash_source(text, format, ClashScan::Inventory)? {
        *source = Some(branch(ParsedFormat::ClashYaml, wrapped));
        return clash_inventory(root, preserve_rules, bodies);
    }
    other_inventory(normalized_text(text), format, preserve_rules, source)
}

// Serialize the same one-node scope directly, without cloning the outbound
// into a second Value tree. Serde still escapes both the node and its tag.
fn leaf_scope(node: &Value, tag: &str) -> serde_json::Result<String> {
    #[derive(serde::Serialize)]
    struct Scope<'a> {
        outbounds: [&'a Value; 1],
        route: Route<'a>,
    }
    #[derive(serde::Serialize)]
    struct Route<'a> {
        #[serde(rename = "final")]
        target: Target<'a>,
    }
    #[derive(serde::Serialize)]
    struct Target<'a> {
        #[serde(rename = "type")]
        kind: &'static str,
        outbound: &'a str,
    }
    serde_json::to_string(&Scope {
        outbounds: [node],
        route: Route {
            target: Target {
                kind: "route",
                outbound: tag,
            },
        },
    })
}

// Check protocol semantics (including credentials, transport and port), not just
// schema shape. This temporary validation scope never becomes the profile route.
fn validate_leaf(node: &Value) -> Result<(), NodeReason> {
    if options::is_builtin_or_special_outbound(node) {
        return Err(NodeReason::Special);
    }
    let Some(tag) = node["tag"]
        .as_str()
        .filter(|s| !s.is_empty() && s.trim() == *s)
    else {
        return Err(NodeReason::Identity);
    };
    let scope = leaf_scope(node, tag).map_err(|_| NodeReason::KernelSchema)?;
    let config = zero_config::RuntimeConfig::parse(&scope).map_err(|error| match error {
        zero_config::ConfigError::ParseConfig(_) => NodeReason::KernelSchema,
        zero_config::ConfigError::InvalidOutbound(_) => NodeReason::KernelProtocol,
        _ => NodeReason::KernelOther,
    })?;
    if matches!(
        config.outbounds[0].protocol,
        zero_config::OutboundProtocolConfig::VlessReverse
    ) {
        return Err(NodeReason::Special);
    }
    Ok(())
}

// Only the existing invalid counter is broken down. Unsupported main
// protocols and duplicate tags retain their own counters and admission rules.
#[derive(Default)]
pub(super) struct InvalidNodes {
    total: usize,
    rows: Vec<NodeIssue>,
    other: usize,
}

fn protocol_class(raw: &str) -> NodeProtocol {
    use NodeProtocol::*;
    let raw = raw.trim();
    if raw.len() > 16 {
        return Other;
    }
    match raw.to_ascii_lowercase().as_str() {
        "ss" | "shadowsocks" => Shadowsocks,
        "ssr" | "shadowsocksr" => Ssr,
        "vmess" => Vmess,
        "vless" => Vless,
        "trojan" => Trojan,
        "socks" | "socks5" => Socks5,
        "http" | "https" => Http,
        "hysteria2" | "hy2" => Hysteria2,
        "hysteria" => Hysteria,
        "mieru" => Mieru,
        _ => Other,
    }
}

impl InvalidNodes {
    pub(super) fn record(&mut self, source: NodeSource, raw: &str, reason: NodeReason) {
        self.total += 1;
        let protocol = protocol_class(raw);
        if let Some(row) = self
            .rows
            .iter_mut()
            .find(|r| (r.source, r.protocol, r.reason) == (source, protocol, reason))
        {
            row.count += 1;
        } else if self.rows.len() < NodeIssues::LIMIT {
            self.rows.push(NodeIssue {
                source,
                protocol,
                reason,
                count: 1,
            });
        } else {
            self.other += 1;
        }
    }

    pub(super) fn rejected(&mut self, source: NodeSource, raw: &Value, unsupported: bool) {
        let kind = raw.get("type").and_then(Value::as_str).unwrap_or_default();
        let reason = if unsupported {
            NodeReason::Unsupported
        } else {
            raw.as_object()
                .map(|obj| conversion_failure(obj, protocol_class(kind)))
                .unwrap_or(NodeReason::Shape)
        };
        self.record(source, kind, reason);
    }
}

// Called only after the original converter rejected this item. Classify
// stages, never kernel error text, protocol parameters or guessed values.
fn conversion_failure(obj: &Map<String, Value>, protocol: NodeProtocol) -> NodeReason {
    use NodeProtocol::*;
    use NodeReason as R;
    let has = |key: &str| {
        obj.get(key)
            .and_then(Value::as_str)
            .is_some_and(|s| !s.trim().is_empty())
    };
    if obj.contains_key("dialer-proxy") && !has("dialer-proxy") {
        return R::Dialer;
    }
    if !has("name") || !has("type") {
        return R::Identity;
    }
    if protocol == Shadowsocks && has("plugin") {
        return R::Plugin;
    }
    if !has("server")
        || obj
            .get("port")
            .and_then(value_as_u64)
            .is_none_or(|n| !(1..=65535).contains(&n))
    {
        return R::Endpoint;
    }
    match protocol {
        Vmess | Vless if !has("uuid") && !has("id") => R::Authentication,
        Shadowsocks | Ssr | Trojan | Hysteria2 | Hysteria | Mieru if !has("password") => {
            R::Authentication
        }
        Hysteria2 | Hysteria => R::Obfuscation,
        Http => R::Tls,
        Mieru => R::Transport,
        Vless if obj.contains_key("reality-opts") || obj.contains_key("reality_opts") => R::Reality,
        Vless | Vmess | Trojan => {
            let ws = obj.contains_key("ws-opts") || obj.contains_key("ws_opts");
            let grpc = obj.contains_key("grpc-opts") || obj.contains_key("grpc_opts");
            match (ws, grpc) {
                (true, false) => R::WebSocket,
                (false, true) => R::Grpc,
                _ => R::Transport,
            }
        }
        _ => R::Option,
    }
}

#[derive(Default)]
struct Nodes {
    tags: BTreeSet<String>,
    leaves: Vec<Value>,
    invalid: InvalidNodes,
    unsupported: usize,
    duplicate: usize,
}

impl Nodes {
    fn admit(&mut self, node: &Value, independent: bool, source: NodeSource) -> bool {
        if let Err(reason) = validate_leaf(node) {
            self.invalid
                .record(source, resolve_outbound_protocol(node), reason);
            return false;
        }
        if !self.tags.insert(node["tag"].as_str().unwrap().to_owned()) {
            self.duplicate += 1;
            return false;
        }
        // A relay landing must never become an unchained node on degradation.
        if independent {
            self.leaves.push(node.clone());
        }
        true
    }

    fn warning(&self) -> Option<AppError> {
        (self.invalid.total + self.duplicate + self.unsupported > 0).then(|| {
            diagnostic(MainFailure::Nodes {
                invalid: self.invalid.total,
                duplicate: self.duplicate,
                unsupported: self.unsupported,
            })
        })
    }
}

fn finish(
    mut parsed: ParsedSubscriptionConfig,
    warning: Option<AppError>,
    source: Value,
) -> AppResult<Inventory> {
    parsed.node_count = count_proxy_nodes(&parsed.content);
    if parsed.node_count == 0 {
        return Err(warning.unwrap_or_else(|| diagnostic(MainFailure::NoUsableNodes)));
    }
    if warning.is_some() {
        parsed.content["_blocked_source"] = if source.is_null() { json!({}) } else { source };
    }
    Ok((parsed, warning))
}

fn clash_inventory(
    mut root: Value,
    preserve_rules: bool,
    bodies: Vec<(String, String)>,
) -> AppResult<Inventory> {
    let mut warning = None;
    let mut nodes = Nodes::default();
    let mut ambiguous = false;
    if let Some(proxies) = root.get_mut("proxies") {
        if let Some(list) = proxies.as_array_mut() {
            list.retain(|raw| {
                let tag = raw["name"].as_str().unwrap_or_default().trim();
                let reserved = matches!(
                    tag.to_ascii_lowercase().as_str(),
                    "direct" | "pass" | "reject" | "block"
                );
                let before = nodes.unsupported;
                let Some(node) = providers::convert_entry_counted(raw, &mut nodes.unsupported)
                else {
                    ambiguous |= reserved;
                    if before == nodes.unsupported {
                        nodes.invalid.rejected(NodeSource::Main, raw, false);
                    }
                    return false;
                };
                let valid = nodes.admit(
                    &node.outbound,
                    node.dialer_proxy.is_none(),
                    NodeSource::Main,
                );
                ambiguous |= !valid && reserved;
                valid
            });
        } else {
            warning = Some(diagnostic(MainFailure::ProxyList));
        }
    }
    let inline_invalid = nodes.invalid.total;
    let mut received = BTreeMap::new();
    for (name, body) in bodies {
        if received.insert(name.clone(), Some(body)).is_some() {
            received.insert(name, None);
        }
    }
    let mut resolved = Vec::new();
    let mut budget = options::MAX_CLASH_REGEX_STEPS_TOTAL;
    for (index, p) in declarations(&mut root, &mut warning) {
        let result = (|| {
            let items = if let Some(inline) = &p.inline_payload {
                providers::convert_items(inline, Some(&mut nodes.invalid))
            } else {
                let remote = received
                    .remove(&p.name)
                    .flatten()
                    .ok_or_else(|| provider_error(MainFailure::ProviderMissing, Some(index)))
                    .and_then(|body| {
                        providers::payload(&body, index, Some(&mut nodes.invalid))
                            .map_err(|e| parse_failure(e, MainFailure::ProviderFormat))
                    });
                match remote {
                    Ok(items) => items,
                    Err(error) => {
                        // An explicit HTTP payload is inline inventory, not proof
                        // of a download. Keep the dependency blocked until ready.
                        let Some(items) = root["proxy-providers"][&p.name]["payload"].as_array()
                        else {
                            return Err(error);
                        };
                        warning.get_or_insert(error);
                        providers::convert_items(items, Some(&mut nodes.invalid))
                    }
                }
            };
            let mut items = providers::filter_inventory(&p, items, &mut budget, &mut nodes.invalid)
                .map_err(|e| {
                    if e.details.is_some() {
                        e
                    } else {
                        provider_error(MainFailure::ProviderFilter, Some(index))
                    }
                })?;
            items.retain(|item| {
                nodes.admit(
                    &item.outbound,
                    item.dialer_proxy.is_none(),
                    NodeSource::Provider,
                )
            });
            if items.is_empty() {
                return Err(provider_error(MainFailure::ProviderEmpty, Some(index)));
            }
            Ok(items)
        })();
        match result {
            Ok(items) => resolved.push((p.name, items)),
            Err(error) => {
                warning.get_or_insert(error);
            }
        }
    }
    if !received.is_empty() {
        warning.get_or_insert_with(|| diagnostic(MainFailure::ProviderResolve));
    }
    let import = ClashImport::Remote { preserve_rules };
    let explicit = root["rules"]
        .as_array()
        .and_then(|r| r.last())
        .and_then(Value::as_str)
        .and_then(|s| s.split_once(','))
        .is_some_and(|(kind, _)| kind.trim().eq_ignore_ascii_case("MATCH"));
    let composed = compose_clash_inner(&root, &resolved, import, Some(&mut warning));
    let (mut content, remote_rule_sets) = match composed {
        Ok((content, sets)) => {
            if warning.is_none() {
                warning = group_issue(&root, &content, &resolved, &nodes.tags);
            }
            if count_proxy_nodes(&content) as usize != nodes.tags.len() {
                warning.get_or_insert_with(|| diagnostic(MainFailure::Relay));
            }
            (content, sets)
        }
        Err(error) => {
            warning.get_or_insert(error);
            (json!({"outbounds":nodes.leaves}), Vec::new())
        }
    };
    // Only an isolated leaf failure may be advisory. Composition has checked
    // explicit rule targets; group_issue has checked each declared member.
    // Dynamic expansion, duplicate aliases and relay dependencies are not proof
    // of independence. Never use an advisory to bypass host/kernel validation.
    let mut advisory = None;
    if let Some(error) = nodes.warning() {
        let dynamic = root["proxy-groups"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|g| {
                g.as_object()
                    .is_some_and(|o| o.keys().any(|k| k.starts_with("include") || k == "use"))
            });
        if warning.is_none()
            && !ambiguous
            && !dynamic
            && nodes.duplicate == 0
            && nodes.invalid.total == inline_invalid
            && nodes.leaves.len() == nodes.tags.len()
        {
            advisory = Some(error);
        } else {
            warning.get_or_insert(error);
        }
        if nodes.invalid.total > 0 {
            let summary = NodeIssues {
                disposition: if advisory.is_some() {
                    NodeDisposition::Advisory
                } else {
                    NodeDisposition::Blocking
                },
                dynamic,
                relay: nodes.leaves.len() != nodes.tags.len(),
                provider: nodes.invalid.total != inline_invalid,
                ambiguous,
                duplicates: nodes.duplicate > 0,
                rows: nodes.invalid.rows,
                other: nodes.invalid.other,
            };
            if summary.total() == Some(nodes.invalid.total) {
                if let Some(detail) = warning
                    .as_mut()
                    .or(advisory.as_mut())
                    .and_then(|err| err.details.as_mut())
                    .and_then(Value::as_object_mut)
                {
                    detail.insert("node_issues".into(), json!(summary));
                }
            }
        }
    }
    let mut source = Value::Null;
    if warning.is_some() {
        // Keep Zero's existing implicit final only for a complete candidate
        // or the unchanged first source group. A pruned group cannot authorize
        // the next group or direct. MATCH is never rewritten here.
        if !explicit
            && root["proxy-groups"][0]["name"].as_str().map(str::trim)
                != content["route"]["final"]["outbound"].as_str()
        {
            if let Some(route) = content.get_mut("route").and_then(Value::as_object_mut) {
                route.remove("final");
            }
        }
        source =
            json!({"rules":strings(&root["rules"]),"proxy-groups":groups(&root["proxy-groups"])});
        if count_proxy_nodes(&content) == 0 {
            content = json!({"outbounds":nodes.leaves});
        }
    }
    let (parsed, blocked) = finish(
        ParsedSubscriptionConfig {
            content,
            format: SubscriptionFormat::ClashYaml,
            remote_rule_sets,
            node_count: 0,
        },
        warning,
        source,
    )?;
    Ok((parsed, blocked.or(advisory)))
}

/// Project only names, group kinds and ordered members. Discard ambiguous
/// identities rather than making an ambiguous reference a selectable node.
pub(super) fn preview_groups(groups: &mut Vec<Value>, nodes: &mut BTreeSet<String>) {
    let mut names = nodes.clone();
    let mut conflicts = BTreeSet::new();
    for group in groups.iter() {
        if let Some(name) = group["tag"].as_str() {
            if name == "PASS" || !names.insert(name.to_owned()) {
                conflicts.insert(name.to_owned());
            }
        }
    }
    if !nodes.insert("PASS".to_owned()) {
        conflicts.insert("PASS".to_owned());
    }
    groups.retain_mut(|group| {
        if group["tag"]
            .as_str()
            .is_none_or(|tag| conflicts.contains(tag))
        {
            return false;
        }
        let Some(row) = group.as_object_mut() else {
            return false;
        };
        row.retain(|key, _| matches!(key.as_str(), "tag" | "type" | "outbounds" | "proxies"));
        for members in row.values_mut().filter_map(Value::as_array_mut) {
            members.retain(|item| item.as_str().is_some_and(|name| !conflicts.contains(name)));
        }
        true
    });
    prune_empty_clash_groups(groups, nodes, &mut BTreeSet::new());
}

fn pruned(detail: GroupDiagnostic) -> AppError {
    group_failure(AppError::invalid_argument(CLASH), detail)
}

fn group_binding(group: &Value) -> GroupBinding {
    let include = [
        ("include-all", "include_all"),
        ("include-all-proxies", "include_all_proxies"),
        ("include-all-providers", "include_all_providers"),
    ]
    .iter()
    .any(|(key, alias)| {
        group
            .get(*key)
            .or_else(|| group.get(*alias))
            .and_then(Value::as_bool)
            == Some(true)
    });
    match (
        group.get("proxies").is_some(),
        group.get("use").is_some(),
        include,
    ) {
        (true, false, false) => GroupBinding::Explicit,
        (false, true, false) => GroupBinding::Providers,
        (false, false, true) => GroupBinding::Include,
        (false, false, false) => GroupBinding::Unspecified,
        _ => GroupBinding::Mixed,
    }
}

fn graph_failure(error: zero_config::ConfigError) -> GroupDiagnostic {
    use zero_config::ConfigError as E;
    match error {
        E::InvalidOutboundGroup(_) => GroupDiagnostic::GraphGroup {},
        E::InvalidOutbound(_) => GroupDiagnostic::GraphOutbound {},
        E::DuplicateRouteTargetTag { .. } | E::DuplicateTag { .. } => {
            GroupDiagnostic::GraphConflict {}
        }
        E::UndefinedRouteTargetTag { .. } | E::InvalidRouteAction(_) => {
            GroupDiagnostic::GraphTarget {}
        }
        E::ParseConfig(_) | E::UnsupportedSchemaVersion { .. } => GroupDiagnostic::GraphSchema {},
        _ => GroupDiagnostic::GraphOther {},
    }
}

fn group_issue(
    root: &Value,
    content: &Value,
    resolved: &[(String, Vec<ConvertedClashProxy>)],
    admitted: &BTreeSet<String>,
) -> Option<AppError> {
    let groups = root.get("proxy-groups")?;
    let Some(groups) = groups.as_array() else {
        return Some(pruned(GroupDiagnostic::List {}));
    };
    let mut tags: BTreeSet<String> = content["outbounds"]
        .as_array()?
        .iter()
        .filter_map(|n| n["tag"].as_str().map(str::to_owned))
        .collect();
    for (i, g) in groups.iter().enumerate() {
        let group_index = i + 1;
        let Some(name) = g["name"].as_str().map(str::trim).filter(|n| !n.is_empty()) else {
            return Some(pruned(GroupDiagnostic::Name { group_index }));
        };
        if !tags.insert(name.to_owned()) {
            let outbound = content["outbounds"]
                .as_array()?
                .iter()
                .any(|n| n["tag"] == name);
            return Some(pruned(if outbound {
                GroupDiagnostic::OutboundConflict { group_index }
            } else {
                GroupDiagnostic::GroupConflict { group_index }
            }));
        }
        if content["outbound_groups"][i]["tag"] != name {
            return Some(pruned(GroupDiagnostic::Alignment {
                group_index,
                declared_groups: groups.len(),
                converted_groups: content["outbound_groups"].as_array().map_or(0, Vec::len),
                binding: group_binding(g),
            }));
        }
        if g.get("type").is_some_and(|t| {
            !matches!(
                t.as_str(),
                Some("select" | "url-test" | "fallback" | "load-balance" | "relay")
            )
        }) {
            return Some(pruned(GroupDiagnostic::GroupType { group_index }));
        }
    }
    // A validated dialer chain keeps the source tag on an appended relay,
    // not on its renamed landing leaf. Only admit actual converted chains;
    // missing targets and the complete graph still undergo validation below.
    for chain in content["outbound_groups"]
        .as_array()
        .into_iter()
        .flatten()
        .skip(groups.len())
    {
        if chain["type"] == "relay" {
            if let Some(tag) = chain["tag"].as_str().filter(|tag| admitted.contains(*tag)) {
                tags.insert(tag.to_owned());
            }
        }
    }
    for (i, g) in groups.iter().enumerate() {
        if g.get("use").is_some_and(|v| {
            v.as_array().is_none_or(|a| {
                a.iter().any(|p| {
                    !resolved
                        .iter()
                        .any(|(name, _)| Some(name.as_str()) == p.as_str().map(str::trim))
                })
            })
        }) {
            return Some(diagnostic(MainFailure::ProviderMissing));
        }
        let group_index = i + 1;
        if let Some(value) = g.get("proxies") {
            let Some(members) = value.as_array() else {
                return Some(pruned(GroupDiagnostic::MemberList { group_index }));
            };
            for (j, member) in members.iter().enumerate() {
                let member_index = j + 1;
                let problem = match member.as_str() {
                    None => GroupDiagnostic::MemberType {
                        group_index,
                        member_index,
                    },
                    Some(s) if s.trim().is_empty() => GroupDiagnostic::MemberEmpty {
                        group_index,
                        member_index,
                    },
                    Some(s) if !matches!(clash_target(s, &tags), ClashTarget::Outbound(_)) => {
                        GroupDiagnostic::MemberReference {
                            group_index,
                            member_index,
                        }
                    }
                    _ => continue,
                };
                return Some(pruned(problem));
            }
        }
    }
    // Validate references/cycles before a skipped-node diagnostic can be
    // treated as advisory. Do not load rule sets in a parser validation scope.
    let scope = json!({"outbounds":content["outbounds"],"outbound_groups":content["outbound_groups"],
        "route":{"final":content["route"]["final"]}});
    if let Err(error) = zero_config::RuntimeConfig::parse(&scope.to_string()) {
        return Some(pruned(graph_failure(error)));
    }
    None
}

// Only source routing fields. Never copy the subscription, provider URLs,
// headers, arbitrary mapping members or protocol credentials into metadata.
fn strings(value: &Value) -> Vec<&str> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect()
}
fn groups(value: &Value) -> Vec<Value> {
    value.as_array().into_iter().flatten().map(|g|json!({
        "name":g["name"].as_str(),"type":g["type"].as_str(),"proxies":strings(&g["proxies"]),
        "use":strings(&g["use"]),"filter":g["filter"].as_str(),"exclude-filter":g["exclude-filter"].as_str().or_else(||g["exclude_filter"].as_str()),
        "include-all":g["include-all"].as_bool().or_else(||g["include_all"].as_bool()),
        "include-all-proxies":g["include-all-proxies"].as_bool().or_else(||g["include_all_proxies"].as_bool()),
        "include-all-providers":g["include-all-providers"].as_bool().or_else(||g["include_all_providers"].as_bool()),
        "strategy":g["strategy"].as_str(),"tolerance":g["tolerance"].as_u64(),
    })).collect()
}

fn other_inventory(
    text: &str,
    format: SubscriptionFormat,
    preserve_rules: bool,
    observed: &mut Option<ParsedSource>,
) -> AppResult<Inventory> {
    let decoded = match decode_base64(text) {
        Ok(bytes) => Some(bytes),
        Err(error) if is_base64_budget_exceeded_error(&error) => {
            return Err(parse_failure(error, MainFailure::TooLarge))
        }
        Err(_) => None,
    };
    let raw = decoded
        .as_deref()
        .and_then(|b| std::str::from_utf8(b).ok())
        .map(normalized_text);
    let wrapped = raw.is_some();
    let raw = raw.unwrap_or(text);
    let auto = format == SubscriptionFormat::Auto;
    let mut warning = None;
    let mut source = Value::Null;
    let mut parsed = if (auto || format == SubscriptionFormat::ZeroBase64Json)
        && raw.starts_with('{')
    {
        let value = serde_json::from_str::<Value>(raw)
            .map_err(|_| diagnostic(MainFailure::JsonResponse))?;
        if is_response_envelope(&value) {
            return Err(diagnostic(MainFailure::JsonResponse));
        }
        if auto && singbox::looks_like_singbox_config(&value) {
            *observed = Some(branch(ParsedFormat::SingBox, wrapped));
            let entries = value["outbounds"]
                .as_array()
                .ok_or_else(|| diagnostic(MainFailure::SingBox))?;
            let groups:Vec<_> = entries.iter().filter(|e|matches!(e["type"].as_str(),Some("selector"|"urltest")))
                .map(|e|json!({"type":e["type"].as_str(),"tag":e["tag"].as_str(),"outbounds":strings(&e["outbounds"]),"default":e["default"].as_str()})).collect();
            let rules = &value["route"]["rules"];
            if !rules.is_null() && rules.as_array().is_none_or(|a| !a.is_empty()) {
                warning = Some(diagnostic(MainFailure::RuleKind));
            }
            let content = singbox::convert_subscription(&value).unwrap_or_else(|_| {
                warning = Some(diagnostic(MainFailure::SingBox));
                let leaves: Vec<_> = entries
                    .iter()
                    .filter_map(|entry| {
                        let obj = entry.as_object()?;
                        if obj.contains_key("detour") {
                            return None;
                        }
                        let kind = string_field(obj, "type")?.to_ascii_lowercase();
                        let protocol = singbox::build_singbox_protocol(&kind, obj).ok()?;
                        Some(json!({"tag":string_field(obj,"tag")?,"protocol":protocol}))
                    })
                    .collect();
                json!({"outbounds":leaves})
            });
            if content["outbound_groups"].as_array().map_or(0, Vec::len) < groups.len() {
                warning.get_or_insert_with(|| {
                    pruned(GroupDiagnostic::Count {
                        declared_groups: groups.len(),
                        converted_groups: content["outbound_groups"].as_array().map_or(0, Vec::len),
                    })
                });
            }
            source = json!({"groups":groups,"rules":routing_fields(rules),"final":value["route"]["final"].as_str()});
            converted_auto(Ok(content), SING_BOX)?
        } else {
            if decoded.is_none() {
                return Err(diagnostic(MainFailure::PlainZero));
            }
            let mut parsed = zero_subscription(value)
                .map_err(|e| parse_failure(e, MainFailure::JsonResponse))?;
            *observed = Some(branch(ParsedFormat::ZeroBase64Json, true));
            if parsed.content.get("_blocked_source").is_some() {
                warning = Some(diagnostic(MainFailure::JsonResponse))
            }
            if parsed
                .content
                .pointer("/route/final")
                .is_none_or(Value::is_null)
            {
                warning = Some(diagnostic(MainFailure::Route))
            }
            match extract_zero_url_rule_sets(&parsed.content) {
                Ok(sets) => parsed.remote_rule_sets = sets,
                Err(_) => warning = Some(diagnostic(MainFailure::RuleProviderMissing)),
            }
            parsed
        }
    } else if auto && surge::has_section_first(raw) && surge::looks_like_surge_config(raw) {
        *observed = Some(branch(ParsedFormat::Surge, wrapped));
        let (leaves, rules, groups) = surge::inventory_parts(raw);
        if rules.len() > 1
            || rules.first().is_some_and(|r| {
                !r.split_once(',').is_some_and(|(k, v)| {
                    k.trim().eq_ignore_ascii_case("FINAL") && !v.contains(',')
                })
            })
        {
            warning = Some(diagnostic(MainFailure::RuleKind));
        }
        let content = surge::convert_subscription(raw).unwrap_or_else(|_| {
            warning = Some(diagnostic(MainFailure::Surge));
            json!({"outbounds":leaves})
        });
        if content["outbound_groups"].as_array().map_or(0, Vec::len) < groups.len() {
            warning.get_or_insert_with(|| {
                pruned(GroupDiagnostic::Count {
                    declared_groups: groups.len(),
                    converted_groups: content["outbound_groups"].as_array().map_or(0, Vec::len),
                })
            });
        }
        let members: Vec<_> = groups
            .into_iter()
            .filter_map(|line| {
                let (tag, items) = line.split_once('=')?;
                let members: Vec<_> = items
                    .split(',')
                    .map(str::trim)
                    .filter(|item| !item.contains('=') && !item.contains("://"))
                    .collect();
                Some(json!({"name":tag.trim(),"members":members}))
            })
            .collect();
        source = json!({"rules":rules,"groups":members});
        converted_auto(Ok(content), SURGE)?
    } else if (auto || format == SubscriptionFormat::Uri)
        && uri_list::looks_like_uri_line(raw.lines().next().unwrap_or_default())
    {
        *observed = Some(branch(ParsedFormat::Uri, wrapped));
        let mut nodes = Nodes::default();
        let lines = uri_list::parse_lines(raw, Some(&mut |_| nodes.invalid.total += 1))
            .map_err(|_| diagnostic(MainFailure::Uri))?;
        for node in lines {
            nodes.admit(&node, true, NodeSource::Main);
        }
        warning = nodes.warning();
        if nodes.leaves.is_empty() {
            return Err(diagnostic(MainFailure::NoUsableNodes));
        }
        let content = uri_list::config(nodes.leaves).map_err(|_| diagnostic(MainFailure::Uri))?;
        let (parsed, _) = finish(uri_subscription(content), None, Value::Null)?;
        return Ok((parsed, warning));
    } else {
        parse_remote_diagnosed(text, format, preserve_rules, observed)
            .map_err(|e| parse_failure(e, MainFailure::Parse))?
    };
    let mut nodes = Nodes::default();
    let entries = parsed.content["outbounds"]
        .as_array_mut()
        .ok_or_else(|| diagnostic(MainFailure::NoUsableNodes))?;
    entries.retain(|n| {
        matches!(resolve_outbound_protocol(n), "direct" | "block")
            || nodes.admit(n, false, NodeSource::Main)
    });
    if let Some(error) = nodes.warning() {
        warning.get_or_insert(error);
    }
    finish(parsed, warning, source)
}

fn routing_fields(value: &Value) -> Value {
    match value {
        Value::Object(obj) => Value::Object(
            obj.iter()
                .filter(|(key, _)| {
                    matches!(
                        key.as_str(),
                        "type"
                            | "mode"
                            | "rules"
                            | "invert"
                            | "action"
                            | "outbound"
                            | "inbound"
                            | "network"
                            | "protocol"
                            | "ip_version"
                            | "domain"
                            | "domain_suffix"
                            | "domain_keyword"
                            | "domain_regex"
                            | "geosite"
                            | "geoip"
                            | "source_geoip"
                            | "ip_cidr"
                            | "ip_is_private"
                            | "source_ip_cidr"
                            | "source_ip_is_private"
                            | "port"
                            | "source_port"
                            | "port_range"
                            | "source_port_range"
                            | "process_name"
                            | "process_path"
                            | "process_path_regex"
                            | "package_name"
                            | "rule_set"
                            | "rule_set_ip_cidr_match_source"
                            | "network_type"
                            | "network_is_expensive"
                            | "network_is_constrained"
                            | "user_id"
                            | "method"
                            | "no_drop"
                            | "strategy"
                            | "sniffer"
                            | "timeout"
                    )
                })
                .map(|(k, v)| (k.clone(), routing_fields(v)))
                .collect(),
        ),
        Value::Array(a) => Value::Array(a.iter().map(routing_fields).collect()),
        other => other.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use SubscriptionFormat::Auto;

    const NODE: &str = "proxies: [{name: A, type: socks5, server: example.invalid, port: 1080}]";
    const PLAN:&str="proxy-providers: {one: {type: http, url: 'https://one.invalid/nodes'}, two: {type: http, url: 'https://two.invalid/nodes'}}";

    fn inventory(text: &str) -> AppResult<Inventory> {
        parse_remote_inventory(text, Auto, true, vec![])
    }

    fn check_saved_projection(content: &Value, routing: Option<&str>, count: usize) {
        use crate::configuration::user_endpoints;
        use crate::kernel::zero::config::policy_groups_from_config;
        use crate::models::proxy_config::ProxyConfig;
        use crate::services::proxy_config::{get, require_routing_ready};
        use crate::state::app_state::AppState;

        let profile: ProxyConfig = serde_json::from_value(json!({
            "id":"fixture", "name":"fixture", "position":0, "revision":1,
            "createdAtUnixMs":1, "updatedAtUnixMs":1, "content":content,
            "subscription":{"url":"https://example.invalid/fixture", "routingState":routing}
        }))
        .unwrap();
        let active = routing.is_none().then_some("fixture");
        let state = AppState::with_test_configs(Default::default(), vec![profile], active);
        let db = AppState::open_in_dir(state.db().data_dir()).unwrap();
        let saved = db.get_proxy_config("fixture").unwrap().unwrap();
        assert_eq!(saved.content.as_ref(), Some(content));
        assert_eq!(require_routing_ready(&saved).is_ok(), routing.is_none());
        let visible = get(&db, "fixture").unwrap().content.unwrap();
        assert!(visible.get("_blocked_source").is_none());
        assert_eq!(visible["outbound_groups"], content["outbound_groups"]);
        let source = user_endpoints::active_source(&db).unwrap();
        assert_eq!(source.is_some(), routing.is_none());
        let projected = policy_groups_from_config(source.as_ref().unwrap_or(&visible));
        assert_eq!(projected.len(), count);
        let groups = content["outbound_groups"].as_array().unwrap();
        assert_eq!(groups.len(), count);
        for (group, row) in groups.iter().zip(projected) {
            assert_eq!(group["tag"], row.name);
            assert_eq!(group["type"], row.kind);
            let members: Vec<_> = row.outbounds.into_iter().map(|m| m.tag).collect();
            assert_eq!(group["outbounds"], json!(members));
        }
    }

    #[test]
    fn subscription_clash_pass_preview_is_ordered_and_never_runnable() {
        let text = format!(
            "{NODE}\nproxy-groups:
  - {{name: Good, type: select, proxies: [A]}}
  - {{name: Mixed, type: url-test, proxies: [A,PASS,DIRECT,Good], url: 'https://private.invalid/test'}}
  - {{name: Parent, type: select, proxies: [Mixed,Good]}}
rules: ['MATCH,Parent']"
        );
        let (parsed, issue) = inventory(&text).unwrap();
        assert_eq!(issue.unwrap().details.unwrap()["group"]["member_index"], 2);
        assert!(parsed.content.get("route").is_none());
        assert!(parsed.content.get("_blocked_source").is_some());
        let groups = &parsed.content["outbound_groups"];
        assert_eq!(groups[0]["outbounds"], json!(["A"]));
        assert_eq!(
            groups[1]["outbounds"],
            json!(["A", "PASS", "direct", "Good"])
        );
        assert_eq!(groups[2]["outbounds"], json!(["Mixed", "Good"]));
        assert!(!groups.to_string().contains("private.invalid"));
        check_saved_projection(&parsed.content, Some("blocked"), 3);
    }

    #[test]
    fn subscription_clash_provider_pass_requires_exact_identity() {
        let source = "proxy-providers: {Pool: {type: http, url: 'https://example.invalid/feed'}}
proxy-groups: [{name: G, type: select, proxies: [PaSs,DIRECT], use: [Pool]}]
rules: ['MATCH,G']";
        let parse = |text: &str| {
            let body = NODE.replace("name: A", "name: PaSs");
            parse_remote_inventory(text, Auto, true, vec![("Pool".into(), body)]).unwrap()
        };
        for (target, expected, blocked) in [
            ("PaSs", json!(["PaSs", "direct"]), false),
            ("PASS", json!(["PASS", "direct", "PaSs"]), true),
            ("pass", json!(["direct", "PaSs"]), true),
        ] {
            let (parsed, warning) = parse(&source.replace("PaSs", target));
            assert_eq!(warning.is_some(), blocked);
            assert_eq!(parsed.content.get("route").is_none(), blocked);
            assert_eq!(parsed.content["outbound_groups"][0]["outbounds"], expected);
        }
    }

    #[test]
    fn explicit_member_refers_to_converted_dialer_chain_not_landing() {
        let leaf = "{name: B, type: socks5, server: example.invalid, port: 1081, dialer-proxy: A}";
        let inline = NODE.replace(']', &format!(", {leaf}]"));
        let dynamic =
            format!("{NODE}\nproxy-providers: {{p: {{type: inline, payload: [{leaf}]}}}}");
        for (source, extra) in [(inline, ""), (dynamic, ", use: [p]")] {
            let input = format!("{source}\nproxy-groups: [{{name: T, proxies: [G,A]}}, {{name: G, proxies: [B,A]{extra}}}]\nrules: ['MATCH,T']");
            let (parsed, issue) = inventory(&input).unwrap();
            let graph = &parsed.content["outbound_groups"];
            assert_eq!(graph.as_array().unwrap().len(), 3);
            assert_eq!(graph[0]["outbounds"], json!(["G", "A"]));
            assert_eq!(graph[1]["outbounds"], json!(["B", "A"]));
            assert_eq!(graph[2]["tag"], "B");
            assert_eq!(graph[2]["type"], "relay");
            assert_eq!(graph[2]["proxies"][0], "A");
            assert_eq!(
                graph[2]["proxies"][1],
                parsed.content["outbounds"][3]["tag"]
            );
            assert_ne!(graph[2]["proxies"][1], "B");
            assert_eq!(parsed.content["route"]["final"]["outbound"], "T");
            assert_eq!(parsed.node_count, 2);
            assert!(issue.is_none());
            assert!(parsed.content.get("_blocked_source").is_none());
            assert!(zero_config::RuntimeConfig::parse(&parsed.content.to_string()).is_ok());
            let profile = serde_json::from_value(json!({
                "id":"fixture", "name":"fixture", "createdAtUnixMs":1, "updatedAtUnixMs":1,
                "content":parsed.content,"subscription":{"url":"https://example.invalid/fixture"}
            }))
            .unwrap();
            let dir = tempfile::tempdir().unwrap();
            let bundle = crate::configuration::compose::build_runtime_config(
                &Default::default(),
                &profile,
                dir.path(),
                None,
            )
            .unwrap();
            crate::configuration::compose::validate_kernel_candidate(&bundle).unwrap();
            assert_eq!(bundle.kernel_config["outbound_groups"], *graph);
            assert_eq!(
                bundle.kernel_config["route"]["final"],
                parsed.content["route"]["final"]
            );
            for invalid in [
                input.replace("[B,A]", "[missing,A]"),
                input.replace("name: G", "name: A"),
                input.replace("[B,A]", "[T,B,A]"),
                input.replace("dialer-proxy: A", "dialer-proxy: B"),
            ] {
                let (rejected, warning) = inventory(&invalid).unwrap();
                assert!(warning.is_some());
                assert!(rejected.content.get("_blocked_source").is_some());
            }
        }
    }

    #[test]
    fn group_diagnostic_distinguishes_declarations_references_and_graph() {
        for (groups, expected) in [
            ("{}", json!({"cause":"list"})),
            ("[{proxies: [A]}]", json!({"cause":"name","group_index":1})),
            (
                "[{name: A, proxies: [A]}]",
                json!({"cause":"outbound_conflict","group_index":1}),
            ),
            (
                "[{name: G, proxies: [A]}, {name: G, proxies: [A]}]",
                json!({"cause":"group_conflict","group_index":2}),
            ),
            (
                "[{name: G, type: PRIVATE, proxies: [A]}]",
                json!({"cause":"group_type","group_index":1}),
            ),
            (
                "[{name: G, proxies: {}, include-all: true}]",
                json!({"cause":"member_list","group_index":1}),
            ),
            (
                "[{name: G, proxies: [A, 3]}]",
                json!({"cause":"member_type","group_index":1,"member_index":2}),
            ),
            (
                "[{name: G, proxies: [A, ' ']}]",
                json!({"cause":"member_empty","group_index":1,"member_index":2}),
            ),
            (
                "[{name: G, proxies: [A, PRIVATE]}]",
                json!({"cause":"member_reference","group_index":1,"member_index":2}),
            ),
            (
                "[{name: G, proxies: [H]}, {name: H, proxies: [G]}]",
                json!({"cause":"graph_group"}),
            ),
        ] {
            let (parsed, issue) = inventory(&format!("{NODE}\nproxy-groups: {groups}")).unwrap();
            assert!(parsed.content.get("_blocked_source").is_some());
            let issue = issue.unwrap();
            assert!(!issue.message.contains("PRIVATE"));
            assert_eq!(
                issue.details,
                Some(json!({"source":"main","kind":"group_pruned","group":expected}))
            );
        }
        for (fields, binding) in [
            ("proxies: [missing]", "explicit"),
            ("use: [p]", "providers"),
            ("include-all: true", "include"),
            ("use: [p], include-all: true", "mixed"),
            ("type: select", "unspecified"),
        ] {
            let input = format!("{NODE}\nproxy-providers: {{p: {{type: inline, payload: [{{name: B, type: socks5, server: example.invalid, port: 1081}}]}}}}\nproxy-groups: [{{name: X, {fields}, filter: '^none'}},{{name: G, proxies: [A]}}]");
            let (parsed, issue) = inventory(&input).unwrap();
            assert_eq!(
                issue.unwrap().details.unwrap()["group"],
                json!({"cause":"alignment","binding":binding,"group_index":1,"declared_groups":2,"converted_groups":1})
            );
            assert!(parsed.content["route"].get("final").is_none());
        }
        let sing = json!({"outbounds":[{"tag":"A","type":"socks","server":"example.invalid","server_port":1080},{"type":"selector","tag":"G","outbounds":[]}],"route":{"final":"A"}}).to_string();
        for input in [sing.as_str(), "[Proxy]\nA = socks5, example.invalid, 1080\n[Proxy Group]\nG = select, missing\n[Rule]\nFINAL,A"] {
            let (_, issue) = inventory(input).unwrap();
            assert_eq!(issue.unwrap().details.unwrap()["group"], json!({"cause":"count","declared_groups":1,"converted_groups":0}));
        }
    }

    #[test]
    fn group_diagnostic_maps_only_typed_kernel_errors() {
        use zero_config::ConfigError as E;
        for (error, cause) in [
            (E::InvalidOutboundGroup("PRIVATE".into()), "graph_group"),
            (E::InvalidOutbound("PRIVATE".into()), "graph_outbound"),
            (
                E::DuplicateRouteTargetTag {
                    tag: "PRIVATE".into(),
                },
                "graph_conflict",
            ),
            (
                E::DuplicateTag {
                    scope: "PRIVATE",
                    tag: "PRIVATE".into(),
                },
                "graph_conflict",
            ),
            (
                E::UndefinedRouteTargetTag {
                    tag: "PRIVATE".into(),
                },
                "graph_target",
            ),
            (E::InvalidRouteAction("PRIVATE".into()), "graph_target"),
            (
                E::UnsupportedSchemaVersion {
                    found: 3,
                    supported: 1,
                },
                "graph_schema",
            ),
            (
                E::ParseConfig(serde_json::from_str::<Value>("PRIVATE").unwrap_err()),
                "graph_schema",
            ),
            (E::InvalidRuntime("PRIVATE".into()), "graph_other"),
        ] {
            assert_eq!(json!(graph_failure(error)), json!({"cause":cause}));
        }
    }

    #[test]
    fn group_diagnostic_same_visible_count_does_not_prove_validity() {
        let payload: Vec<_> = (0..154).map(|i| json!({"name":format!("n{i}"),"type":"socks5","server":"example.invalid","port":1080+i})).collect();
        let mut groups: Vec<_> = (0..61)
            .map(
                |i| json!({"name":format!("g{i}"),"type":"select","use":["p"],"filter":"^n[0-9]$"}),
            )
            .collect();
        let nested: Vec<_> = (1..=16).map(|i| format!("g{i}")).collect();
        groups[0] = json!({"name":"g0","type":"select","proxies":nested});
        groups[1]["type"] = json!("url-test");
        let mut root = json!({"proxy-providers":{"p":{"type":"inline","payload":payload}},"proxy-groups":groups,"rules":["MATCH,g0"]});
        let parse = |root: &Value| inventory(&serde_yaml::to_string(root).unwrap()).unwrap();
        let (valid, issue) = parse(&root);
        assert!(issue.is_none());
        assert_eq!(valid.node_count, 154);
        assert_eq!(
            valid.content["outbound_groups"][0]["outbounds"],
            json!(nested)
        );
        assert_eq!(valid.content["outbound_groups"][1]["type"], "url_test");
        assert!(valid.content["outbound_groups"].as_array().unwrap()[2..=16]
            .iter()
            .all(|g| g["type"] == "selector"));
        assert_eq!(
            valid.content["outbound_groups"][1]["outbounds"]
                .as_array()
                .unwrap()
                .len(),
            10
        );
        check_saved_projection(&valid.content, None, 61);
        root["proxy-groups"][60]["proxies"] = json!(["PRIVATE"]);
        let (blocked, issue) = parse(&root);
        assert_eq!(
            issue.unwrap().details.unwrap()["group"],
            json!({"cause":"member_reference","group_index":61,"member_index":1})
        );
        assert_eq!(
            blocked.content["outbound_groups"],
            valid.content["outbound_groups"]
        );
        check_saved_projection(&blocked.content, Some("blocked"), 61);
        root["rule-providers"] =
            json!({"r":{"type":"http","format":"PRIVATE","url":"https://example.invalid/r"}});
        root["rules"] = json!(["RULE-SET,r,g0", "MATCH,g0"]);
        assert_eq!(
            parse(&root).1.unwrap().details.unwrap()["kind"],
            "rule_provider_format"
        );
        root["rule-providers"]["r"]["format"] = json!("mrs");
        root["rule-providers"]["r"]["behavior"] = json!("ipcidr");
        let (parsed, issue) = parse(&root);
        assert_eq!(parsed.remote_rule_sets.len(), 1);
        assert_eq!(issue.unwrap().details.unwrap()["kind"], "group_pruned");
    }

    #[test]
    fn node_conversion_priority_and_admission() {
        let mut proxies: Vec<_> = (0..154).map(|i|json!({"name":format!("n{i}"),"type":"socks5","server":"example.invalid","port":1080+i})).collect();
        let mut groups: Vec<_> = (0..61)
            .map(|i| json!({"name":format!("g{i}"),"type":"select","proxies":["n1","n0"]}))
            .collect();
        groups[0]["proxies"] = json!((1..=16).map(|i| format!("g{i}")).collect::<Vec<_>>());
        groups[1]["type"] = json!("url-test");
        groups[1]["proxies"] = json!((0..10).map(|i| format!("n{i}")).collect::<Vec<_>>());
        proxies[1]["dialer-proxy"] = json!("n0");
        for i in 0..8 {
            proxies.push(
                json!({"name":format!("x{i}"),"type":"socks5","server":"example.invalid","port":0}),
            );
        }
        let mut root = json!({"proxies":proxies,"proxy-groups":groups,"rules":["MATCH,g0"]});
        let inspect = |value: &Value, blocked: bool, kind: Value| {
            let (parsed, issue) = inventory(&serde_yaml::to_string(value).unwrap()).unwrap();
            assert_eq!(parsed.node_count, 154);
            assert_eq!(parsed.content.get("_blocked_source").is_some(), blocked);
            let detail = issue.unwrap().details.unwrap();
            assert_eq!(detail["kind"], kind);
            let stats = &detail["node_issues"];
            assert_eq!(
                stats["disposition"],
                if blocked { "blocking" } else { "advisory" }
            );
            assert_eq!(stats["rows"].as_array().unwrap().len(), 1);
            assert_eq!(stats["rows"][0]["count"], 8);
            assert_eq!(
                stats["relay"],
                value["proxies"][1].get("dialer-proxy").is_some()
            );
            assert_eq!(
                stats["dynamic"],
                value["proxy-groups"][60]
                    .as_object()
                    .unwrap()
                    .keys()
                    .any(|k| k.starts_with("include"))
            );
            assert_eq!(stats["provider"], value.get("proxy-providers").is_some());
            assert_eq!(
                stats["rows"][0]["reason"],
                if stats["provider"] == true {
                    "unsupported"
                } else {
                    "endpoint"
                }
            );
            assert_eq!(
                json!(serde_json::from_value::<SubscriptionDiagnostic>(detail.clone()).unwrap()),
                detail
            );
            parsed.content
        };
        let nodes = json!({"nodes":{"invalid":8,"duplicate":0,"unsupported":0}});
        let chained = inspect(&root, true, nodes.clone());
        assert_eq!(chained["outbound_groups"].as_array().unwrap().len(), 62);
        root["proxies"][1]
            .as_object_mut()
            .unwrap()
            .remove("dialer-proxy");
        let independent = inspect(&root, false, nodes.clone());
        assert_eq!(independent["outbound_groups"].as_array().unwrap().len(), 61);
        root["proxy-groups"][60]["proxies"] = json!(["n0", "x0"]);
        inspect(&root, true, json!("group_pruned"));
        root["rules"] = json!(["MATCH,x0"]);
        inspect(&root, true, json!("rule_target_missing"));
        root["rules"] = json!(["MATCH,g0"]);
        root["proxy-groups"][60] = json!({"name":"g60","include-all-proxies":true});
        let dynamic = inspect(&root, true, nodes.clone());
        assert_eq!(dynamic["outbound_groups"].as_array().unwrap().len(), 61);
        assert_eq!(
            dynamic["outbound_groups"][60]["outbounds"]
                .as_array()
                .unwrap()
                .len(),
            154
        );
        root["proxy-groups"][60] = json!({"name":"g60","proxies":["n0"],"include-all":false});
        inspect(&root, true, nodes.clone());
        root["proxy-groups"][60]
            .as_object_mut()
            .unwrap()
            .remove("include-all");
        let mut payload = root["proxies"].as_array_mut().unwrap().split_off(153);
        for entry in payload.iter_mut().skip(1) {
            entry["type"] = json!("unknown");
        }
        root["proxy-providers"] = json!({"p":{"type":"inline","payload":payload}});
        inspect(&root, true, nodes);
    }

    #[test]
    fn node_conversion_protocol_buckets_follow_original_counters() {
        let base = json!({"name":"X","server":"example.invalid","port":443,"uuid":"PRIVATE","password":"PRIVATE"});
        for (kind, fields, expected) in [
            ("trojan", json!({"network":"unknown"}), "transport"),
            ("vmess", json!({"ws-opts":false}), "web_socket"),
            ("vless", json!({"grpc-opts":{}}), "grpc"),
            ("vless", json!({"reality-opts":false}), "reality"),
            ("hysteria2", json!({"obfs":"PRIVATE"}), "obfuscation"),
            ("mieru", json!({"transport":"unknown"}), "transport"),
            ("http", json!({"port":0}), "kernel_protocol"),
            ("ssr", json!({}), "kernel_schema"),
        ] {
            let mut raw = base.clone();
            raw["type"] = json!(kind);
            raw.as_object_mut()
                .unwrap()
                .extend(fields.as_object().unwrap().clone());
            let mut root: Value = serde_yaml::from_str(NODE).unwrap();
            root["proxies"].as_array_mut().unwrap().push(raw);
            let (_, issue) = inventory(&serde_yaml::to_string(&root).unwrap()).unwrap();
            let detail = issue.unwrap().details.unwrap();
            assert_eq!(detail["kind"]["nodes"]["invalid"], 1);
            assert_eq!(detail["node_issues"]["rows"][0]["reason"], expected);
            assert!(!detail.to_string().contains("PRIVATE"));
        }
        let mut root: Value = serde_yaml::from_str(NODE).unwrap();
        let duplicate = root["proxies"][0].clone();
        root["proxies"].as_array_mut().unwrap().extend([
            duplicate,
            json!({"name":"PRIVATE","type":"unknown"}),
            json!({"name":"direct","type":"socks5","port":0}),
        ]);
        let (_, issue) = inventory(&serde_yaml::to_string(&root).unwrap()).unwrap();
        let detail = issue.unwrap().details.unwrap();
        assert_eq!(
            detail["kind"]["nodes"],
            json!({"invalid":1,"unsupported":1,"duplicate":1})
        );
        assert_eq!(detail["node_issues"]["duplicates"], true);
        assert_eq!(detail["node_issues"]["ambiguous"], true);
        assert_eq!(detail["node_issues"]["rows"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn node_conversion_mixed_sources_are_bounded_and_redacted() {
        let malformed = json!([false,{"type":"http"},{"name":"X","type":"socks5","dialer-proxy":false},
            {"name":"X","type":"ss","plugin":"PRIVATE"},{"name":"X","type":"vmess","server":"example.invalid","port":443},
            {"name":"X","type":"socks5","port":0},{"name":"X","type":"http","server":"example.invalid","port":443,"tls":true,"sni":false},
            {"name":"X","type":"http","server":"example.invalid","port":70000},
            {"name":"X","type":"trojan","port":0},false]);
        let mut root: Value = serde_yaml::from_str(NODE).unwrap();
        root["proxies"]
            .as_array_mut()
            .unwrap()
            .extend(malformed.as_array().unwrap().clone());
        let (_, issue) = inventory(&serde_yaml::to_string(&root).unwrap()).unwrap();
        let detail = issue.unwrap().details.unwrap();
        assert_eq!(detail["kind"]["nodes"]["invalid"], 10);
        let summary = &detail["node_issues"];
        assert_eq!(summary["rows"][0]["count"], 2);
        assert_eq!(summary["other"], 1);
        let causes: Vec<_> = summary["rows"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["reason"].as_str().unwrap())
            .collect();
        assert_eq!(
            causes,
            [
                "shape",
                "identity",
                "dialer",
                "plugin",
                "authentication",
                "endpoint",
                "tls",
                "kernel_schema"
            ]
        );
        assert!(!detail.to_string().contains("PRIVATE"));
        let input = format!("{NODE}\n{PLAN}\nrules: ['MATCH,A']");
        let long = "X".repeat(options::MAX_CLASH_REGEX_INPUT_CHARS + 1);
        let bodies=vec![("one".into(),format!("proxies: [{{name: {long}, type: socks5, server: example.invalid, port: 1080}}, {{name: C, type: socks5, server: example.invalid, port: 1080}}]")),
            ("two".into(),"vless://PRIVATE\nvmess://PRIVATE".to_string())];
        let (parsed, issue) = parse_remote_inventory(&input, Auto, true, bodies).unwrap();
        assert!(parsed.content.get("_blocked_source").is_some());
        let detail = issue.unwrap().details.unwrap();
        assert!(!detail.to_string().contains("PRIVATE"));
        let rows = &detail["node_issues"]["rows"];
        assert_eq!(rows[0]["reason"], "prefix_limit");
        assert_eq!(rows[1]["source"], "provider_uri");
        assert_eq!(rows[1]["protocol"], "vless");
        assert_eq!(rows[2]["protocol"], "vmess");
    }

    #[test]
    fn provider_uri_class_is_not_a_protocol_or_a_download_request() {
        let input =
            format!("{PLAN}\nproxy-groups: [{{name: G, use: [one,two]}}]\nrules: ['MATCH,G']");
        let good = "ss://YWVzLTEyOC1nY206dGVzdA@192.0.2.1:443#B";
        for extra in [
            "notice",
            "site: https://site.invalid",
            "unknown://x",
            "socks5h://x:1080",
        ] {
            let body = format!(
                "{good}\nhttp://site.invalid/path\nhttps://site.invalid\nHTTP://bad\n{extra}"
            );
            let (parsed, issue) = parse_remote_inventory(
                &input,
                Auto,
                true,
                vec![("one".into(), NODE.into()), ("two".into(), body)],
            )
            .unwrap();
            assert_eq!(
                parsed.content["outbound_groups"][0]["outbounds"],
                json!(["A", "B"])
            );
            assert!(parsed.content.get("_blocked_source").is_some());
            let detail = issue.unwrap().details.unwrap();
            assert_eq!(
                detail["node_issues"]["rows"],
                json!([
                    {"source":"provider_uri","protocol":"http","reason":"uri","count":3},
                    {"source":"provider_uri","protocol":"other","reason":"uri","count":1}
                ])
            );
            assert!(!detail.to_string().contains("invalid/path"));
        }
    }

    #[test]
    fn provider_uri_concord_http_preserves_selection_and_route() {
        let input = "proxy-providers: {p: {type: http, url: 'https://example.invalid/p'}}\nproxy-groups: [{name: G, type: select, use: [p]}]\nrules: ['DOMAIN,one.invalid,G','MATCH,G']";
        let first = "ss://YWVzLTEyOC1nY206dGVzdA@192.0.2.1:443#S";
        let link = "http://u:p%40ss+%25@proxy.invalid:8080#North%201";
        assert!(uri_list::parse_raw_uri_list(link).is_err());
        let text = format!("{first}\n# comment\n{link}");
        for body in [general_purpose::STANDARD.encode(&text), text] {
            let (parsed, issue) =
                parse_remote_inventory(input, Auto, true, vec![("p".into(), body)]).unwrap();
            assert!(issue.is_none());
            assert_eq!(parsed.node_count, 2);
            assert_eq!(
                parsed.content["outbound_groups"][0]["outbounds"],
                json!(["S", "North 1"])
            );
            check_saved_projection(&parsed.content, None, 1);
            let profile = serde_json::from_value(json!({
                "id":"fixture", "name":"fixture", "createdAtUnixMs":1, "updatedAtUnixMs":1,
                "content":parsed.content, "selections":{"G":"North 1"},
                "subscription":{"url":"https://example.invalid/fixture"}
            }))
            .unwrap();
            let dir = tempfile::tempdir().unwrap();
            let bundle = crate::configuration::compose::build_runtime_config(
                &Default::default(),
                &profile,
                dir.path(),
                None,
            )
            .unwrap();
            crate::configuration::compose::validate_kernel_candidate(&bundle).unwrap();
            let config = &bundle.kernel_config;
            assert_eq!(config["route"]["final"]["outbound"], "G");
            assert_eq!(config["outbound_groups"][0]["selected"], "North 1");
            let leaf = config["outbounds"]
                .as_array()
                .unwrap()
                .iter()
                .find(|n| n["tag"] == "North 1")
                .unwrap();
            assert_eq!(
                leaf["protocol"],
                json!({"type":"http","server":"proxy.invalid","port":8080,"username":"u","password":"p@ss+%"})
            );
        }
        for extra in [
            "unknown://x#X",
            "https://u:p@proxy.invalid:443#T",
            "http://u:p@proxy.invalid:80#S",
        ] {
            let (parsed, issue) = parse_remote_inventory(
                input,
                Auto,
                true,
                vec![("p".into(), format!("{first}\n{link}\n{extra}"))],
            )
            .unwrap();
            assert!(issue.is_some());
            assert!(parsed.content.get("_blocked_source").is_some());
            assert_eq!(
                parsed.content["outbound_groups"][0]["outbounds"],
                json!(["S", "North 1"])
            );
        }
    }

    #[test]
    fn provider_uri_comments_and_explicit_proxy_survive_reparse() {
        let input = "proxy-providers: {p: {type: http, url: 'https://example.invalid/p', prefix: 'P-'}}\nproxy-groups: [{name: G, use: [p]}]\nrules: ['MATCH,G']";
        let link = "http://dTpw@proxy.invalid:8080#North%201";
        let other = "ss://YWVzLTEyOC1nY206dGVzdA@192.0.2.1:443#B";
        assert!(uri_list::parse_raw_uri_list(link).is_err());
        let mut inline = None;
        assert_eq!(
            remote_provider_requests(input, Auto, &mut inline).unwrap(),
            vec![("p".into(), "https://example.invalid/p".into())]
        );
        assert!(inline.is_none());
        let mut source = None;
        let mut parse = |body: String| {
            parse_remote_inventory_diagnosed(
                input,
                Auto,
                true,
                vec![("p".into(), body)],
                &mut source,
            )
            .unwrap()
        };
        let text = format!("# https://site.invalid\r\n{link}\n # notes\n{other}");
        for body in [text.clone(), general_purpose::STANDARD.encode(&text)] {
            let (parsed, issue) = parse(body.clone());
            assert!(issue.is_none(), "{issue:?}");
            let content = &parsed.content;
            assert_eq!(
                content["outbound_groups"][0]["outbounds"],
                json!(["P-North 1", "P-B"])
            );
            assert_eq!(
                content["outbounds"][2]["protocol"],
                json!({"type":"http","server":"proxy.invalid","port":8080,"username":"u","password":"p"})
            );
            assert_eq!(content["route"]["final"]["outbound"], "G");
            assert!(zero_config::RuntimeConfig::parse(&content.to_string()).is_ok());
            check_saved_projection(content, None, 1);
            let strict = parse_provider_source(input, Auto)
                .unwrap()
                .unwrap()
                .resolve(vec![("p".into(), body)], true)
                .unwrap();
            assert_eq!(
                strict.content["outbound_groups"],
                content["outbound_groups"]
            );
        }
        for bad in [
            "http://dTpw@proxy.invalid:8080?unknown#North",
            "http://dTpw@proxy.invalid:8080#B",
        ] {
            let (blocked, warning) = parse(format!("{bad}\n# comment\n{other}"));
            assert!(warning.is_some());
            assert_eq!(
                blocked.content["outbound_groups"][0]["outbounds"],
                json!(["P-B"])
            );
            assert!(blocked.content.get("_blocked_source").is_some());
            assert_eq!(
                blocked.content["outbounds"][2]["protocol"]["type"],
                "shadowsocks"
            );
            check_saved_projection(&blocked.content, Some("blocked"), 1);
        }
    }

    #[test]
    fn discovered_inline_tree_matches_fresh_inventory() {
        let snapshot = |result: AppResult<Inventory>| {
            result
                .map(|(parsed, issue)| {
                    (
                        parsed.content,
                        parsed.format,
                        parsed.node_count,
                        parsed.remote_rule_sets,
                        json!(issue),
                    )
                })
                .map_err(|error| json!(error))
        };
        for plain in [
            format!("{NODE}\nrules: ['MATCH,A']"),
            format!("{NODE}\nproxy-groups: [{{name: G, proxies: [A]}}]\nrules: ['MATCH,G']"),
            format!("{NODE}\nrules: ['MATCH,missing']"),
            NODE.replace("1080", "70000"),
        ] {
            for text in [plain.clone(), general_purpose::STANDARD.encode(&plain)] {
                for preserve in [true, false] {
                    let mut inline = None;
                    assert!(remote_provider_requests(&text, Auto, &mut inline)
                        .unwrap()
                        .is_empty());
                    assert!(inline.is_some());
                    let mut source = None;
                    let parsed =
                        parse_negotiated_inventory(&text, inline, preserve, None, &mut source);
                    assert_eq!(source, Some(branch(ParsedFormat::ClashYaml, text != plain)));
                    let fresh = parse_remote_inventory(&text, Auto, preserve, vec![]);
                    assert_eq!(snapshot(parsed), snapshot(fresh));
                }
            }
        }
        for text in [format!("{NODE}\n{PLAN}"), format!("{NODE}\nerror: true")] {
            let mut inline = None;
            remote_provider_requests(&text, Auto, &mut inline).unwrap();
            assert!(inline.is_none());
        }
    }

    #[test]
    fn inline_provider_never_generates_a_download_or_counts_a_placeholder() {
        let input = "proxy-providers: {local: {type: inline, payload: [{name: A, type: socks5, server: example.invalid, port: 1080}]}}\nproxy-groups: [{name: G, use: [local]}]\nrules: []";
        assert!(remote_provider_requests(input, Auto, &mut None)
            .unwrap()
            .is_empty());
        let (parsed, issue) = inventory(input).unwrap();
        assert_eq!(parsed.node_count, 1);
        assert!(issue.is_none());
        assert!(inventory(&input.replace("socks5", "direct")).is_err());
    }

    #[test]
    fn failed_rule_provider_keeps_nested_graph_without_a_route() {
        let input = format!(
            "{NODE}\nproxy-groups:
  - {{name: T, type: select, proxies: [F,A]}}
  - {{name: F, type: fallback, proxies: [U,A]}}
  - {{name: U, type: url-test, proxies: [A]}}
  - {{name: L, type: load-balance, proxies: [A]}}
rule-providers: {{r: {{type: http, format: unsupported}}}}
rules: ['DOMAIN,a.invalid,T','DOMAIN,b.invalid,F','DOMAIN,c.invalid,U','RULE-SET,r,T','MATCH,L']"
        );
        let (blocked, issue) = inventory(&input).unwrap();
        assert!(parse_remote_content(&input, Auto).is_err());
        let detail = issue.unwrap().details.unwrap();
        assert_eq!(detail["kind"], "rule_provider_format");
        assert_eq!(detail["index"], 4);
        let saved = &blocked.content;
        check_saved_projection(saved, Some("blocked"), 4);
        assert!(saved.get("_blocked_source").is_some());
        assert!(saved.get("route").is_none());
        assert!(blocked.remote_rule_sets.is_empty());
        assert_eq!(
            saved["outbound_groups"],
            json!([
                {"tag":"T","type":"selector","outbounds":["F","A"]},
                {"tag":"F","type":"fallback","outbounds":["U","A"]},
                {"tag":"U","type":"url_test","outbounds":["A"]},
                {"tag":"L","type":"load_balance","outbounds":["A"]}
            ])
        );
        let fixed = input.replace(
            "format: unsupported",
            "format: yaml, url: 'https://example.invalid/r'",
        );
        let (full, issue) = inventory(&fixed).unwrap();
        assert!(issue.is_none());
        assert_eq!(full.content["outbound_groups"], saved["outbound_groups"]);
        assert_eq!(full.content["outbounds"], saved["outbounds"]);
        assert_eq!(full.content["route"]["final"]["outbound"], "L");
    }

    #[test]
    fn hydration_preserves_independent_groups_and_resolves_use_in_source_order() {
        let input = format!(
            "{NODE}\n{PLAN}\nproxy-groups:
  - {{name: S, proxies: [A]}}
  - {{name: P, use: [two,one], filter: '^B'}}
  - {{name: X, use: [two,one]}}
  - {{name: Y, include-all-providers: true, use: [two]}}
  - {{name: Z, include-all: true, exclude-filter: '^C'}}
rules: ['MATCH,P']"
        );
        let mut bodies = vec![("two".into(), NODE.replace("name: A", "name: C"))];
        let (partial, issue) = parse_remote_inventory(&input, Auto, true, bodies.clone()).unwrap();
        assert!(issue.is_some());
        assert!(partial.content.get("_blocked_source").is_some());
        assert!(partial.content.get("route").is_none());
        assert_eq!(partial.content["outbound_groups"][0]["tag"], "S");
        assert_eq!(partial.content["outbound_groups"][1]["tag"], "X");
        assert_eq!(partial.node_count, 2);
        check_saved_projection(&partial.content, Some("pending"), 4);
        bodies.push(("one".into(), NODE.replace("name: A", "name: B")));
        let (full, issue) = parse_remote_inventory(&input, Auto, true, bodies).unwrap();
        assert!(issue.is_none());
        assert!(full.content.get("_blocked_source").is_none());
        assert_eq!(full.content["route"]["final"]["outbound"], "P");
        assert_eq!(full.node_count, 3);
        check_saved_projection(&full.content, None, 5);
        for leaf in partial.content["outbounds"].as_array().unwrap() {
            assert!(full.content["outbounds"].as_array().unwrap().contains(leaf));
        }
        let groups = full.content["outbound_groups"].as_array().unwrap();
        assert_eq!(groups.len(), 5);
        for (group, (tag, members)) in groups.iter().zip([
            ("S", json!(["A"])),
            ("P", json!(["B"])),
            ("X", json!(["C", "B"])),
            ("Y", json!(["B", "C"])),
            ("Z", json!(["A", "B"])),
        ]) {
            assert_eq!(group["tag"], tag);
            assert_eq!(group["outbounds"], members);
        }
    }

    #[test]
    fn inline_and_first_provider_batch_do_not_wait_for_remaining_bodies() {
        let input = format!("{NODE}\n{PLAN}\nrules: ['MATCH,A']");
        let (parsed, issue) = inventory(&input).unwrap();
        assert_eq!(parsed.node_count, 1);
        assert_eq!(
            issue.unwrap().details,
            Some(json!(SubscriptionDiagnostic::Main {
                kind: MainFailure::ProviderMissing,
                index: Some(1),
                connect_stage: None,
                group: None,
                node_issues: None,
                declaration: None,
            }))
        );
        assert!(parsed.content.get("_blocked_source").is_some());
        let only =
            format!("{PLAN}\nproxy-groups: [{{name: G, use: [one,two]}}]\nrules: ['MATCH,G']");
        assert!(inventory(&only).is_err());
        let mut bodies = vec![("one".to_owned(), NODE.to_owned())];
        let (parsed, issue) = parse_remote_inventory(&only, Auto, true, bodies.clone()).unwrap();
        assert_eq!(parsed.node_count, 1);
        assert!(issue.is_some());
        bodies.push(("two".into(), NODE.replace("name: A", "name: B")));
        let (full, issue) = parse_remote_inventory(&only, Auto, true, bodies).unwrap();
        assert_eq!(full.node_count, 2);
        assert!(issue.is_none());
        assert_eq!(full.content["route"]["final"]["outbound"], "G");
        assert!(full.content.get("_blocked_source").is_none());
    }

    #[test]
    fn declaration_and_payload_failures_are_isolated_and_redacted() {
        let input = format!("{NODE}\n{PLAN}\nrules: ['MATCH,A']");
        let bad = input.replace("https://one.invalid/nodes", "file:///PRIVATE");
        assert_eq!(
            remote_provider_requests(&bad, Auto, &mut None).unwrap(),
            vec![("two".into(), "https://two.invalid/nodes".into())]
        );
        for text in [&input, &bad] {
            let mut bodies = vec![("two".into(), NODE.replace("name: A", "name: B"))];
            if text == &input {
                bodies.push(("one".into(), "error: PRIVATE".into()));
            }
            let (parsed, issue) = parse_remote_inventory(text, Auto, true, bodies).unwrap();
            assert_eq!(parsed.node_count, 2);
            let error = issue.unwrap();
            assert!(!error.message.contains("PRIVATE"));
            assert!(!error.details.unwrap().to_string().contains("PRIVATE"));
            assert!(!parsed.content["_blocked_source"]
                .to_string()
                .contains("PRIVATE"));
        }
    }

    #[test]
    fn implicit_final_requires_complete_inventory_and_original_group_order() {
        for suffix in ["", "rules: []", "proxy-groups: []\nrules: []"] {
            let (parsed, issue) = inventory(&format!("{NODE}\n{suffix}")).unwrap();
            assert!(issue.is_none());
            assert_eq!(parsed.content["route"]["final"]["outbound"], "direct");
        }
        for suffix in [
            PLAN,
            "proxy-groups: [{name: G, proxies: [missing]}, {name: H, proxies: [A]}]",
            "rules: ['INVALID,x,A']",
        ] {
            let (parsed, issue) = inventory(&format!("{NODE}\n{suffix}")).unwrap();
            assert!(issue.is_some());
            assert!(parsed.content.pointer("/route/final").is_none());
        }
        let (explicit, issue) =
            inventory(&format!("{NODE}\n{PLAN}\nrules: ['MATCH,DIRECT']")).unwrap();
        assert!(issue.is_some());
        assert_eq!(explicit.content["route"]["final"]["outbound"], "direct");
    }

    #[test]
    fn http_backup_is_inventory_not_a_successful_download() {
        let input = "proxy-providers: {p: {type: http, url: 'https://example.invalid/p', payload: [{name: A, type: socks5, server: example.invalid, port: 1080}]}}";
        let (parsed, issue) = inventory(input).unwrap();
        assert_eq!(parsed.node_count, 1);
        assert!(issue.is_some());
        assert!(parsed.content.pointer("/route/final").is_none());
        assert_eq!(
            remote_provider_requests(input, Auto, &mut None)
                .unwrap()
                .len(),
            1
        );
    }

    #[test]
    fn empty_rules_and_explicit_final_are_distinct_from_failed_conversion() {
        let grouped = format!("{NODE}\nproxy-groups: [{{name: G, type: select, proxies: [A]}}]");
        let (empty, issue) = inventory(&format!("{grouped}\nrules: []")).unwrap();
        assert!(issue.is_none());
        assert_eq!(empty.content["route"]["rules"], json!([]));
        assert_eq!(empty.content["route"]["final"]["outbound"], "G");
        let text = format!("{grouped}\nrules: ['UNKNOWN,PRIVATE,A','MATCH,REJECT']");
        let (blocked, issue) = inventory(&text).unwrap();
        assert_eq!(blocked.node_count, 1);
        assert!(issue.is_some());
        assert_eq!(
            blocked.content["_blocked_source"]["rules"],
            json!(["UNKNOWN,PRIVATE,A", "MATCH,REJECT"])
        );
        let (opted_out, issue) = parse_remote_inventory(&text, Auto, false, vec![]).unwrap();
        assert!(issue.is_none());
        assert_eq!(opted_out.content["route"]["final"]["outbound"], "block");
    }

    #[test]
    fn leaf_scope_preserves_nested_values_and_escaped_tags() {
        for tag in ["A", "节点\"\\\nB", "x\u{0}y"] {
            let node = json!({"tag":tag,"protocol":{"type":"socks5","port":1080,
                "server":"example.invalid","extra":[true,null,{"tag":tag}]}});
            let expected = json!({"outbounds":[node],
                "route":{"final":{"type":"route","outbound":tag}}});
            assert_eq!(leaf_scope(&node, tag).unwrap(), expected.to_string());
        }
    }

    #[test]
    fn invalid_leaf_is_advisory_only_without_dependencies() {
        let mixed = NODE.replace(
            "]",
            ", {name: B, type: socks5, server: example.invalid, port: 70000}]",
        );
        let (valid, issue) = inventory(&format!("{mixed}\nrules: ['MATCH,A']")).unwrap();
        assert_eq!(valid.node_count, 1);
        assert!(issue.is_some());
        assert!(valid.content.get("_blocked_source").is_none());
        for suffix in [
            "rules: ['MATCH,B']",
            "proxy-groups: [{name: G, proxies: [B,A]}]",
            "proxy-groups: [{name: G, proxies: [A], filter: '['}]",
            "proxy-groups: [{name: G, proxies: [G]}]",
        ] {
            let (blocked, issue) = inventory(&format!("{mixed}\n{suffix}")).unwrap();
            assert_eq!(blocked.node_count, 1);
            assert!(blocked.content.get("_blocked_source").is_some());
            assert!(issue.is_some());
        }
        assert!(inventory(&NODE.replace("1080", "0")).is_err());
        let mixed_zero = NODE.replace(
            "]",
            ", {name: B, type: socks5, server: example.invalid, port: 0}]",
        );
        let (valid_zero, issue) = inventory(&format!("{mixed_zero}\nrules: ['MATCH,A']")).unwrap();
        assert_eq!(valid_zero.node_count, 1);
        assert!(issue.is_some());
        assert!(valid_zero.content.get("_blocked_source").is_none());
        let (blocked_zero, issue) =
            inventory(&format!("{mixed_zero}\nrules: ['MATCH,B']")).unwrap();
        assert_eq!(blocked_zero.node_count, 1);
        assert!(issue.is_some());
        assert!(blocked_zero.content.get("_blocked_source").is_some());
        assert!(inventory(&NODE.replace("name: A", "name: direct")).is_err());
        assert!(inventory(&NODE.replace("name: A", "name: A, dialer-proxy: missing")).is_err());
    }

    #[test]
    fn native_placeholders_and_invalid_protocols_do_not_count() {
        let mut native = json!({"outbounds":[{"tag":"direct","protocol":{"type":"direct"}},{"tag":"fake","protocol":{"type":"unknown"}}],"route":{"rules":[],"final":{"type":"route","outbound":"n"}}});
        let encode = |v: &Value| general_purpose::STANDARD.encode(v.to_string());
        assert!(inventory(&encode(&native)).is_err());
        native["outbounds"].as_array_mut().unwrap().push(
            json!({"tag":"n","protocol":{"type":"socks5","server":"example.invalid","port":1080}}),
        );
        let (parsed, issue) = inventory(&encode(&native)).unwrap();
        assert_eq!(parsed.node_count, 1);
        assert!(issue.is_some());
    }
}
