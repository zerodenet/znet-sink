use super::*;
use crate::services::rule_artifact::{compile_remote, compile_rule_payload};

const FORMAT: &str = "clash-domain-mrs";
fn decode(body: &[u8]) -> Result<RuleSet, RuleFailure> {
    super::decode(body, Kind::Domain)
}
fn parse(raw: &[u8]) -> Result<RuleSet, RuleFailure> {
    super::parse(raw, Kind::Domain)
}

// Independently written with Mihomo v1.19.12 DomainSet.WriteBin + zstd 1.5.7 --check.
// one.test; one.test with .zone.test or *.zone.test, respectively.
const EXACT: &[u8] = &[
    0x28, 0xb5, 0x2f, 0xfd, 0x04, 0x58, 0xfd, 0x00, 0x00, 0x98, 0x4d, 0x52, 0x53, 0x01, 0x00, 0x01,
    0x01, 0xaa, 0xaa, 0x00, 0x08, 0x74, 0x73, 0x65, 0x74, 0x2e, 0x65, 0x6e, 0x6f, 0x04, 0x00, 0x60,
    0x98, 0x9d, 0xdf, 0xb1, 0xcc, 0xe0, 0x02, 0x2d, 0x76, 0x5a, 0xd9, 0xed,
];
const SUB_ONLY: &[u8] = &[
    0x28, 0xb5, 0x2f, 0xfd, 0x04, 0x58, 0x55, 0x01, 0x00, 0xc0, 0x4d, 0x52, 0x53, 0x01, 0x00, 0x02,
    0x00, 0x09, 0x00, 0x6a, 0xaa, 0xaa, 0x0b, 0x74, 0x73, 0x65, 0x74, 0x2e, 0x65, 0x6e, 0x6f, 0x7a,
    0x2e, 0x2b, 0x07, 0x00, 0x20, 0xcf, 0xcc, 0x0c, 0xc0, 0xc0, 0x95, 0x1c, 0x35, 0x09, 0x00, 0x19,
    0x67, 0x40, 0x0b, 0x4e, 0x3d, 0x3a, 0xb4,
];
const SINGLE_LABEL: &[u8] = &[
    0x28, 0xb5, 0x2f, 0xfd, 0x04, 0x58, 0x55, 0x01, 0x00, 0xc0, 0x4d, 0x52, 0x53, 0x01, 0x00, 0x02,
    0x00, 0x09, 0x00, 0x6a, 0xaa, 0xaa, 0x0b, 0x74, 0x73, 0x65, 0x74, 0x2e, 0x65, 0x6e, 0x6f, 0x7a,
    0x2e, 0x2a, 0x07, 0x00, 0x20, 0xcf, 0xcc, 0x0c, 0xc0, 0xc0, 0x95, 0x1c, 0x35, 0x09, 0x00, 0x19,
    0x67, 0x40, 0x0b, 0xf5, 0x85, 0x09, 0x68,
];
const MULTI_WORD: &[u8] = &[
    0x28, 0xb5, 0x2f, 0xfd, 0x04, 0x58, 0x8d, 0x03, 0x00, 0x64, 0x05, 0x4d, 0x52, 0x53, 0x01, 0x00,
    0x02, 0x00, 0x22, 0x00, 0x20, 0x00, 0x03, 0xaa, 0xaa, 0xad, 0x55, 0x55, 0x55, 0x52, 0xaa, 0x00,
    0x00, 0x06, 0xaa, 0x00, 0x55, 0x74, 0x73, 0x65, 0x74, 0x2e, 0x39, 0x78, 0x38, 0x69, 0x37, 0x66,
    0x36, 0x66, 0x35, 0x75, 0x34, 0x73, 0x33, 0x2e, 0x32, 0x2b, 0x31, 0x30, 0x79, 0x78, 0x77, 0x76,
    0x75, 0x74, 0x73, 0x72, 0x71, 0x70, 0x6f, 0x6e, 0x6d, 0x6c, 0x6b, 0x6a, 0x69, 0x68, 0x67, 0x66,
    0x65, 0x64, 0x63, 0x62, 0x61, 0x2e, 0x39, 0x38, 0x37, 0x36, 0x35, 0x34, 0x33, 0x32, 0x31, 0x30,
    0x7a, 0x0b, 0x00, 0x8d, 0xd4, 0x02, 0x30, 0x0c, 0x84, 0x8c, 0x23, 0x04, 0x01, 0x40, 0x40, 0x98,
    0x83, 0x69, 0x0e, 0xab, 0x49, 0x02, 0xc8, 0x38, 0x03, 0x5a, 0xee, 0x09, 0xe2, 0x7e,
];

#[test]
fn subscription_mrs_requires_lossless_domain_semantics() {
    let exact = compile_rule_payload(EXACT, FORMAT, "geo").unwrap();
    assert_eq!(exact, compile_remote(EXACT, FORMAT, "geo").unwrap());
    let rules = decode(MULTI_WORD).unwrap().rules;
    assert_eq!(rules.len(), 3);
    for expected in [
        Rule::DomainExact(
            "abcdefghijklmnopqrstuvwxyz0123456789.abcdefghijklmnopqrstuvwxy0123456789.test".into(),
        ),
        Rule::DomainExact("suffix.test".into()),
        Rule::DomainSuffix("suffix.test".into()),
    ] {
        assert!(rules.contains(&expected));
    }
    for body in [SUB_ONLY, SINGLE_LABEL] {
        let failure = decode(body).unwrap_err();
        assert_eq!(diagnostic(failure), "unsupported_pattern");
        assert_eq!(failure.diagnostic()["kind"], "unsupported_pattern");
        assert!(compile_remote(body, FORMAT, "geo").is_err());
    }
    for fmt in [
        "clash-domain-auto",
        "clash-domain-text",
        "clash-ipcidr-mrs",
        "mrs",
    ] {
        assert!(compile_remote(EXACT, fmt, "geo").is_err());
    }
    assert!(compile_remote(b"one.test", FORMAT, "geo").is_err());
}

#[test]
fn subscription_mrs_rejects_bad_envelopes_and_budgets() {
    for n in 0..EXACT.len() {
        assert!(decode(&EXACT[..n]).is_err());
    }
    for extra in [EXACT, &[0][..], &[0x50, 0x2a, 0x4d, 0x18, 0, 0, 0, 0][..]] {
        assert!(decode(&[EXACT, extra].concat()).is_err());
    }
    let mut corrupt = EXACT.to_vec();
    *corrupt.last_mut().unwrap() ^= 1;
    assert_eq!(decode(&corrupt).unwrap_err(), Shape);
    assert_eq!(diagnostic(Shape), "invalid_body");
    let mut large_window = EXACT.to_vec();
    large_window[5] = 0x78; // 32 MiB, otherwise the same valid frame.
    assert!(zstd::decode_all(&large_window[..]).is_ok());
    assert_eq!(decode(&large_window).unwrap_err(), Budget);
    assert_eq!(diagnostic(Budget), "decompression_limit");
    let large = zstd::encode_all(&vec![0; MAX_OUTPUT + 1][..], 1).unwrap();
    assert_eq!(decode(&large).unwrap_err(), Budget);
    let mut oversized = EXACT.to_vec();
    oversized.resize(MAX_DOWNLOAD + 1, 0);
    assert!(decode(&oversized).is_err());
}

#[test]
fn subscription_mrs_rejects_malformed_tree_even_with_valid_compression() {
    let raw = decompress(EXACT).unwrap();
    for n in 0..raw.len() {
        assert!(parse(&raw[..n]).is_err());
    }
    let mut trailing = raw.clone();
    trailing.push(0);
    assert!(parse(&trailing).is_err());
    // Magic/version, behavior, empty count, reserved extra, payload version,
    // leaf padding/root/missing terminal, tree padding/early close, invalid label.
    for (offset, value) in [
        (0, 0),
        (3, 2),
        (4, 1),
        (12, 0),
        (20, 1),
        (21, 2),
        (30, 1),
        (37, 1),
        (36, 0),
        (46, 1),
        (53, 0xab),
        (62, 0xff),
        (65, b'.'), // consecutive dots in one..est
    ] {
        let mut bad = raw.clone();
        bad[offset] = value;
        assert!(
            decode(&zstd::encode_all(&bad[..], 1).unwrap()).is_err(),
            "offset {offset}"
        );
    }
    for offset in [5, 13, 22, 38, 54] {
        let mut bad = raw.clone();
        bad[offset..offset + 8].fill(0xff);
        assert!(parse(&bad).is_err());
    }
    let mut duplicate = decompress(MULTI_WORD).unwrap();
    duplicate[12] = 1;
    assert!(parse(&duplicate).is_err()); // fewer insertions than distinct apexes
    duplicate[12] = 2;
    let labels = 46 + 8 * (2 + 3); // two leaf words, three topology words
    assert_eq!(&duplicate[labels..labels + 7], b"tset.9x");
    duplicate[labels + 6] = b'9';
    assert!(parse(&duplicate).is_err());
}
