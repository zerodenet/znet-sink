use super::*;
use crate::services::rule_artifact::compile_rule_payload;
use zero_rule::{
    zrs::{VerifiedRuleSet, VerifyMode},
    PreparedRuleQuery,
};

const FORMAT: &str = "clash-ipcidr-mrs";

// Construct wire bytes independently, including the mapped IPv4 prefix.
fn frame(count: u64, ranges: &[(u128, u128)]) -> Vec<u8> {
    let mut bytes = b"MRS\x01\x01".to_vec();
    bytes.extend(count.to_be_bytes());
    bytes.extend(0u64.to_be_bytes());
    bytes.push(1);
    bytes.extend((ranges.len() as u64).to_be_bytes());
    for (lo, hi) in ranges {
        bytes.extend(lo.to_be_bytes());
        bytes.extend(hi.to_be_bytes());
    }
    zstd::encode_all(&bytes[..], 1).unwrap()
}
const V4: u128 = 0xffff << 32;
const V4_END: u128 = V4 + u32::MAX as u128;

#[test]
fn subscription_mrs_ipcidr_extremes_do_not_widen() {
    for (base, max) in [(V4, V4_END), (0, u128::MAX)] {
        for (lo, hi) in [
            (base, max),
            (base, base),
            (max, max),
            (base + 1, max),
            (base, max - 1),
            (base + 1, max - 1),
        ] {
            let body = frame(256, &[(lo, hi)]);
            let zrs = compile_rule_payload(&body, FORMAT, "ip").unwrap();
            let set = VerifiedRuleSet::from_bytes(&zrs, VerifyMode::FullChecksum).unwrap();
            assert_eq!(set.metadata().entry_count(), 1);
            for probe in [base, base + 1, base + 2, max - 2, max - 1, max] {
                let ip = if base == V4 {
                    IpAddr::V4(((probe - base) as u32).into())
                } else {
                    IpAddr::V6(probe.into())
                };
                let query = PreparedRuleQuery::new(None, Some(ip)).unwrap();
                assert_eq!(
                    set.matches(&query),
                    (lo..=hi).contains(&probe),
                    "{lo}..={hi} at {ip}"
                );
            }
        }
    }
}

#[test]
fn subscription_mrs_ipcidr_bad_ranges_are_atomic() {
    for ranges in [
        vec![],
        vec![(V4, V4), (3, 2)],
        vec![(V4, 1 << 64)],
        vec![(0, V4)],
        vec![(1, 1), (V4, V4)],
        vec![(3, 4), (1, 2)],
        vec![(0, 5), (5, 6)],
        vec![(1, 2), (1, 2)],
        vec![(V4, V4 + 3), (V4 + 2, V4 + 5)],
        vec![(0, u128::MAX), (u128::MAX, u128::MAX)],
    ] {
        assert!(
            compile_rule_payload(&frame(10, &ranges), FORMAT, "ip").is_err(),
            "{ranges:?}"
        );
    }
    let adjacent = frame(2, &[(V4, V4 + 1), (V4 + 2, V4 + 3)]);
    let zrs = compile_rule_payload(&adjacent, FORMAT, "ip").unwrap();
    assert_eq!(
        VerifiedRuleSet::from_bytes(&zrs, VerifyMode::FullChecksum)
            .unwrap()
            .metadata()
            .entry_count(),
        1
    );
    assert!(compile_rule_payload(&adjacent, "clash-domain-mrs", "ip").is_err());
    let raw = zstd::decode_all(&adjacent[..]).unwrap();
    for (offset, value) in [
        (4, 0),
        (12, 1),
        (20, 1),
        (21, 2),
        (22, 255),
        (29, 0),
        (29, 3),
    ] {
        let mut bad = raw.clone();
        bad[offset] = value;
        assert!(
            compile_rule_payload(&zstd::encode_all(&bad[..], 1).unwrap(), FORMAT, "ip").is_err()
        );
    }
    for bad in [&raw[..raw.len() - 1], &[&raw[..], &[0]].concat()[..]] {
        assert!(compile_rule_payload(&zstd::encode_all(bad, 1).unwrap(), FORMAT, "ip").is_err());
    }
}

#[test]
fn subscription_mrs_ipcidr_expansion_is_bounded() {
    use super::super::{decode, Kind, MAX_OUTPUT};
    // Many almost-full /12 intervals: a compact payload, over 256 Ki CIDRs.
    let intervals: Vec<_> = (1u128..=1200)
        .map(|i| ((i << 116) + 1, ((i + 1) << 116) - 2))
        .collect();
    assert_eq!(
        decode(&frame(300_000, &intervals), Kind::IpCidr).unwrap_err(),
        Budget
    );
    let huge = zstd::encode_all(&vec![0; MAX_OUTPUT + 1][..], 1).unwrap();
    assert_eq!(decode(&huge, Kind::IpCidr).unwrap_err(), Budget);
}
