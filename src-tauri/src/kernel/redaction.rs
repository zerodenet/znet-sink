//! Configuration and credentials never belong in diagnostic records.
use serde_json::Value;

pub(crate) fn sensitive(value: &Value) -> Value {
    match value {
        Value::Object(object) => Value::Object(
            object
                .iter()
                .map(|(key, value)| {
                    (
                        key.clone(),
                        if sensitive_key(key) {
                            Value::String("[redacted]".into())
                        } else {
                            sensitive(value)
                        },
                    )
                })
                .collect(),
        ),
        Value::Array(values) => Value::Array(values.iter().map(sensitive).collect()),
        Value::String(value) => Value::String(text(value)),
        value => value.clone(),
    }
}

pub(crate) fn text(value: &str) -> String {
    const SCHEMES: &[&str] = &[
        "https://",
        "http://",
        "hysteria2://",
        "ss://",
        "trojan://",
        "vless://",
        "vmess://",
    ];
    let mut output = String::with_capacity(value.len());
    let mut remaining = value;
    while let Some(index) = SCHEMES
        .iter()
        .filter_map(|scheme| remaining.find(scheme))
        .min()
    {
        output.push_str(&remaining[..index]);
        output.push_str("[redacted-url]");
        let url = &remaining[index..];
        let end = url
            .char_indices()
            .find_map(|(offset, character)| {
                (offset > 0
                    && (character.is_whitespace()
                        || matches!(character, '"' | '\'' | '<' | '>' | ')' | ']' | '}')))
                .then_some(offset)
            })
            .unwrap_or(url.len());
        remaining = &url[end..];
    }
    output.push_str(remaining);
    redact_inline_keys(&output)
}

fn redact_inline_keys(value: &str) -> String {
    const PREFIXES: &[&str] = &[
        "tskey-auth-",
        "tskey-client-",
        "tskey-api-",
        "tskey-ephemeral-",
        "discoprivkey:",
        "privkey:",
    ];
    let mut output = String::with_capacity(value.len());
    let mut remaining = value;
    while let Some((index, prefix_len)) = find_next_key_prefix(remaining, PREFIXES) {
        output.push_str(&remaining[..index]);
        output.push_str("[redacted-key]");
        let token = &remaining[index..];
        let body = &token[prefix_len..];
        let body_end = body
            .char_indices()
            .find_map(|(offset, character)| {
                (!character.is_ascii_alphanumeric() && !matches!(character, '-' | '_'))
                    .then_some(offset)
            })
            .unwrap_or(body.len());
        remaining = &token[prefix_len + body_end..];
    }
    output.push_str(remaining);
    output
}

fn find_next_key_prefix(haystack: &str, prefixes: &[&str]) -> Option<(usize, usize)> {
    let lower = haystack.to_ascii_lowercase();
    prefixes
        .iter()
        .filter_map(|prefix| lower.find(prefix).map(|index| (index, prefix.len())))
        .min_by_key(|(index, _)| *index)
}

pub(crate) fn sensitive_key(key: &str) -> bool {
    let key: String = key
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|character| character.to_ascii_lowercase())
        .collect();
    matches!(
        key.as_str(),
        "auth"
            | "authkey"
            | "authorization"
            | "config"
            | "content"
            | "cookie"
            | "credentials"
            | "discoprivate"
            | "headers"
            | "machineprivate"
            | "nodeprivate"
            | "password"
            | "presharedkey"
            | "privatekey"
            | "psk"
            | "secret"
            | "token"
            | "uri"
            | "url"
            | "uuid"
    ) || [
        "password",
        "secret",
        "token",
        "url",
        "privatekey",
        "presharedkey",
        "authkey",
        "apikey",
    ]
    .iter()
    .any(|suffix| key.ends_with(suffix))
}

#[cfg(test)]
#[path = "redaction_tests.rs"]
mod tests;
