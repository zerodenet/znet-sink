//! Public local tunnel addresses from the client's selected profile, not peers.
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn configured(source: &Value, endpoints: &[Value]) -> BTreeMap<String, Vec<String>> {
    endpoints
        .iter()
        .filter_map(|endpoint| {
            let id = endpoint["endpoint_id"].as_str()?;
            // Only the known protocol configuration contract declares these addresses.
            if endpoint["protocol"] != "wireguard" {
                return None;
            }
            let legacy = endpoint
                .pointer("/configuration/origin")
                .and_then(Value::as_str)
                == Some("legacy");
            let containers: &[&str] = if legacy {
                &["inbounds", "outbounds"]
            } else {
                &["endpoints"]
            };
            let matches: Vec<_> = containers
                .iter()
                .flat_map(|key| source[*key].as_array().into_iter().flatten())
                .filter(|row| {
                    row.pointer("/protocol/type") == endpoint.get("protocol")
                        && if legacy {
                            ["inbound_tags", "outbound_tags"].iter().any(|key| {
                                endpoint[*key]
                                    .as_array()
                                    .is_some_and(|tags| tags.contains(&row["tag"]))
                            })
                        } else {
                            row["tag"] == endpoint["tag"]
                        }
                })
                .collect();
            // Ambiguous/missing declarations must not borrow another resource's IP.
            if matches.len() != 1 {
                return None;
            }
            let mut seen = BTreeSet::new();
            let addresses: Vec<_> = matches[0]
                .pointer("/protocol/addresses")?
                .as_array()?
                .iter()
                .filter_map(Value::as_str)
                .map(str::trim)
                .filter(|address| !address.is_empty())
                .filter(|address| seen.insert(address.to_string()))
                .map(str::to_string)
                .collect();
            (!addresses.is_empty()).then(|| (id.to_string(), addresses))
        })
        .collect()
}

/// Extract runtime-assigned local Tailnet IP addresses from an
/// `endpoint_details` payload (`zero.endpoint.tailscale.v1`).
pub(super) fn from_tailscale_details(details: &Value) -> Vec<String> {
    if details.get("schema_id").and_then(Value::as_str) != Some("zero.endpoint.tailscale.v1") {
        return Vec::new();
    }
    let Some(items) = details
        .pointer("/details/self_addresses")
        .and_then(Value::as_array)
    else {
        return Vec::new();
    };
    let mut seen = BTreeSet::new();
    items
        .iter()
        .filter_map(Value::as_str)
        .map(str::trim)
        .filter(|addr| !addr.is_empty())
        .filter(|addr| seen.insert((*addr).to_string()))
        .map(str::to_string)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn extracts_deduplicated_tailscale_self_addresses_only_for_tailscale_schema() {
        let payload = json!({
            "schema_id": "zero.endpoint.tailscale.v1",
            "schema_version": 1,
            "details": {
                "self_addresses": [" 100.64.0.12 ", "fd7a:115c:a1e0::12", "100.64.0.12", ""]
            }
        });
        assert_eq!(
            from_tailscale_details(&payload),
            vec!["100.64.0.12".to_string(), "fd7a:115c:a1e0::12".to_string()]
        );

        let wrong_schema = json!({
            "schema_id": "zero.endpoint.wireguard.v1",
            "details": { "self_addresses": ["100.64.0.12"] }
        });
        assert!(from_tailscale_details(&wrong_schema).is_empty());
    }
}
