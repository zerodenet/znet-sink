use gui_lib::models::proxy_config::SubscriptionFormat;
use gui_lib::services::subscription_parser::{decode_base64, parse_subscription_content};

#[test]
fn subscription_base64_accepts_both_alphabets_and_partial_padding() {
    for input in ["+/8=", "+/8", "-_8=", "-_8", "\r\n-\u{2003}_\t8\u{a0}"] {
        assert_eq!(decode_base64(input).unwrap(), [0xfb, 0xff], "{input:?}");
    }
    assert_eq!(decode_base64("Zg=").unwrap(), b"f");
}

#[test]
fn subscription_base64_errors_use_normalized_offsets_and_final_alphabet() {
    for (input, expected) in [
        ("\t\u{2002}", "subscription response must not be empty"),
        (
            "A",
            "subscription response must be base64 encoded: Invalid symbol 61, offset 1.",
        ),
        (
            "Z\u{85}h",
            "subscription response must be base64 encoded: Invalid last symbol 104, offset 1.",
        ),
        (
            "+\n_8=",
            "subscription response must be base64 encoded: Invalid symbol 43, offset 0.",
        ),
        (
            "Zg\u{200b}",
            "subscription response must be base64 encoded: Invalid symbol 226, offset 2.",
        ),
    ] {
        let error = decode_base64(input).unwrap_err();
        assert_eq!(error.code, "invalid_argument");
        assert_eq!(error.message, expected, "{input:?}");
    }
}

#[test]
fn subscription_base64_preserves_late_error_offset_in_large_folded_payload() {
    use base64::{engine::general_purpose, Engine as _};

    let mut compact = general_purpose::STANDARD.encode(vec![0; 64 * 1024]);
    compact.replace_range(8192..8193, "%");
    let mut folded = String::new();
    for line in compact.as_bytes().chunks(76) {
        folded.push_str(std::str::from_utf8(line).unwrap());
        folded.push_str("\r\n\u{2003}");
    }

    let error = decode_base64(&folded).unwrap_err();
    assert_eq!(error.code, "invalid_argument");
    assert_eq!(
        error.message,
        "subscription response must be base64 encoded: Invalid symbol 37, offset 8192."
    );
}

#[test]
fn subscription_parser_accepts_zero_base64_json() {
    let parsed = parse_subscription_content(
        "eyJvdXRib3VuZHMiOlt7InRhZyI6ImRpcmVjdCIsInR5cGUiOiJkaXJlY3QifV0sInJvdXRlIjp7InJ1bGVzIjpbeyJvdXRib3VuZCI6ImRpcmVjdCJ9XX19",
        SubscriptionFormat::Auto,
    )
    .unwrap();

    assert_eq!(parsed.format, SubscriptionFormat::ZeroBase64Json);
    assert!(parsed.content.get("outbounds").is_some());
}

#[test]
fn subscription_parser_rejects_raw_zero_json_in_auto_mode() {
    let error = parse_subscription_content(
        r#"{"outbounds":[{"tag":"hk","type":"trojan"}]}"#,
        SubscriptionFormat::Auto,
    )
    .unwrap_err();

    assert_eq!(error.code, "invalid_argument");
}

#[test]
fn subscription_parser_rejects_unrelated_json() {
    let error =
        parse_subscription_content(r#"{"hello":"world"}"#, SubscriptionFormat::Auto).unwrap_err();

    assert_eq!(error.code, "invalid_argument");
}

#[test]
fn subscription_parser_converts_clash_yaml() {
    let parsed = parse_subscription_content(
        r#"
proxies:
  - name: hk-1
    type: ss
    server: hk.example.com
    port: 8388
    cipher: aes-128-gcm
    password: secret
proxy-groups:
  - name: Proxy
    type: select
    proxies:
      - hk-1
      - DIRECT
rules:
  - DOMAIN-SUFFIX,example.com,Proxy
  - GEOIP,CN,DIRECT
  - MATCH,Proxy
"#,
        SubscriptionFormat::Auto,
    )
    .unwrap();

    assert_eq!(parsed.format, SubscriptionFormat::ClashYaml);
    assert_eq!(parsed.content["outbounds"][2]["tag"], "hk-1");
    assert_eq!(
        parsed.content["outbounds"][2]["protocol"]["type"],
        "shadowsocks"
    );
    assert_eq!(
        parsed.content["outbounds"][2]["protocol"]["server"],
        "hk.example.com"
    );
    assert_eq!(parsed.content["outbounds"][2]["protocol"]["port"], 8388);
    assert_eq!(parsed.content["outbound_groups"][0]["tag"], "Proxy");
    assert_eq!(
        parsed.content["outbound_groups"][0]["outbounds"][1],
        "direct"
    );
    assert_eq!(
        parsed.content["route"]["rules"][0]["condition"]["type"],
        "domain"
    );
    assert_eq!(
        parsed.content["route"]["rules"][1]["action"]["outbound"],
        "direct"
    );
    assert_eq!(parsed.content["route"]["final"]["outbound"], "Proxy");
}

#[test]
fn subscription_parser_converts_base64_clash_yaml() {
    use base64::{engine::general_purpose, Engine as _};
    let yaml = "proxies:\n  - {name: hk-1, type: ss, server: s, port: 1, password: secret}\n";
    let encoded = general_purpose::STANDARD.encode(yaml.as_bytes());

    let parsed = parse_subscription_content(&encoded, SubscriptionFormat::Auto).unwrap();

    assert_eq!(parsed.format, SubscriptionFormat::ClashYaml);
    assert_eq!(parsed.content["outbounds"][2]["tag"], "hk-1");
    assert_eq!(
        parsed.content["outbounds"][2]["protocol"]["type"],
        "shadowsocks"
    );
    assert_eq!(parsed.content["outbounds"][2]["protocol"]["server"], "s");
    assert_eq!(parsed.content["outbounds"][2]["protocol"]["port"], 1);
}
