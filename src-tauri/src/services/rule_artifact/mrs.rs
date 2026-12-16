//! Mihomo MRS v1. Header count is insertions, not domain terminals or merged ranges.
mod ipcidr;
use super::RuleFailure::{self, Budget, Shape};
use super::{provider_entry_failure, ClassicalKind, EntryFailure};
use std::io::Read;
use zero_rule::{Rule, RuleSet};

#[derive(Clone, Copy)]
pub(super) enum Kind {
    Domain = 0,
    IpCidr = 1,
}

impl Kind {
    pub(super) fn from_format(format: &str) -> Option<Self> {
        match format.trim() {
            s if s.eq_ignore_ascii_case("clash-domain-mrs") => Some(Self::Domain),
            s if s.eq_ignore_ascii_case("clash-ipcidr-mrs") => Some(Self::IpCidr),
            _ => None,
        }
    }

    pub(super) fn accepts(self, counts: zero_rule::zrs::RuleTypeCounts) -> bool {
        let expected = match self {
            Self::Domain => counts.domain_exact + counts.domain_suffix,
            Self::IpCidr => u64::from(counts.ipv4_ranges) + u64::from(counts.ipv6_ranges),
        };
        expected > 0 && expected == counts.entry_count()
    }
}
pub(super) const MAX_DOWNLOAD: usize = 8 << 20;
const MAX_OUTPUT: usize = 12 << 20;
const WINDOW_LOG: u32 = 24;
const MAX_EDGES: usize = 8 << 20;
const MAX_NAMES: usize = 256_000;
const MAX_NAME_BYTES: usize = 16 << 20;

pub(super) fn decode(body: &[u8], kind: Kind) -> Result<RuleSet, RuleFailure> {
    if body.len() > MAX_DOWNLOAD {
        return Err(Budget);
    }
    let raw = decompress(body).inspect_err(|e| rejected(diagnostic(*e)))?;
    parse(&raw, kind).inspect_err(|e| {
        rejected(if *e == Budget {
            "conversion_limit"
        } else {
            diagnostic(*e)
        })
    })
}

fn rejected(reason: &'static str) {
    crate::services::file_logger::emit(
        "warn",
        "subscription",
        "subscription.mrs.rejected",
        Some(serde_json::json!({"kind": reason})),
    );
}

// Closed local detail only: no URL, content, domain, or decoder error text.
fn diagnostic(failure: RuleFailure) -> &'static str {
    match failure {
        Budget => "decompression_limit",
        RuleFailure::Classical {
            kind: EntryFailure::UnsupportedPattern,
            ..
        } => "unsupported_pattern",
        _ => "invalid_body",
    }
}

fn decompress(body: &[u8]) -> Result<Vec<u8>, RuleFailure> {
    // Exactly one ordinary frame. Reject skippable frames and trailing bytes.
    if !body.starts_with(&[0x28, 0xb5, 0x2f, 0xfd])
        || zstd::zstd_safe::find_frame_compressed_size(body) != Ok(body.len())
    {
        return Err(Shape);
    }
    // RFC 8878 §3.1.1.1: single-segment window equals content size;
    // otherwise descriptor (log-10)<<3 denotes exactly 2^log bytes.
    let size = zstd::zstd_safe::get_frame_content_size(body).map_err(|_| Shape)?;
    if size.is_some_and(|n| n > MAX_OUTPUT as u64)
        || (body[4] & 0x20 == 0 && u32::from(body[5]) > (WINDOW_LOG - 10) << 3)
    {
        return Err(Budget);
    }
    let mut stream = zstd::Decoder::with_buffer(body).map_err(|_| Shape)?;
    stream.window_log_max(WINDOW_LOG).map_err(|_| Shape)?;
    let mut raw = Vec::new();
    stream
        .take(MAX_OUTPUT as u64 + 1)
        .read_to_end(&mut raw)
        .map_err(|_| Shape)?;
    if raw.len() > MAX_OUTPUT {
        return Err(Budget);
    }
    Ok(raw)
}

fn number(bytes: &mut &[u8]) -> Result<usize, RuleFailure> {
    let mut word = [0; 8];
    bytes.read_exact(&mut word).map_err(|_| Shape)?;
    usize::try_from(u64::from_be_bytes(word)).map_err(|_| Shape)
}

fn words<'a>(bytes: &mut &'a [u8]) -> Result<&'a [u8], RuleFailure> {
    let len = number(bytes)?.checked_mul(8).ok_or(Shape)?;
    let (data, rest) = bytes.split_at_checked(len).ok_or(Shape)?;
    *bytes = rest;
    Ok(data)
}

// Least significant bit first inside each big-endian u64.
fn bit(bitmap: &[u8], i: usize) -> bool {
    bitmap[(i / 8) ^ 7] & (1 << (i % 8)) != 0
}

fn canonical(bitmap: &[u8], bits: usize) -> bool {
    bitmap.len() == bits.div_ceil(64) * 8 && (bits..bitmap.len() * 8).all(|i| !bit(bitmap, i))
}

fn parse(raw: &[u8], kind: Kind) -> Result<RuleSet, RuleFailure> {
    let mut bytes = raw
        .strip_prefix(b"MRS\x01")
        .and_then(|b| b.strip_prefix(&[kind as u8]))
        .ok_or(Shape)?;
    let count = number(&mut bytes)?;
    if !(1..=zero_rule::MAX_RULES).contains(&count) || number(&mut bytes)? != 0 {
        return Err(Shape);
    }
    bytes = bytes.strip_prefix(&[1]).ok_or(Shape)?;
    if matches!(kind, Kind::IpCidr) {
        return ipcidr::ranges(bytes, count);
    }
    let leaves = words(&mut bytes)?;
    let tree = words(&mut bytes)?;
    let edges = number(&mut bytes)?;
    let labels = bytes;
    if !(1..=MAX_EDGES).contains(&edges)
        || edges != labels.len()
        || !canonical(leaves, edges + 1)
        || !canonical(tree, edges * 2 + 1)
        || bit(leaves, 0)
    {
        return Err(Shape);
    }

    // BFS unary degrees: one zero per outgoing edge and a one per node.
    // Node i>0 is reached via labels[i-1]. Never recurse on untrusted depth.
    let mut parents = Vec::with_capacity(edges);
    let mut rules = Vec::new();
    let mut names = 0;
    let mut budget = MAX_NAME_BYTES;
    for node in 0..=edges {
        let start = parents.len();
        if start < node {
            return Err(Shape);
        }
        while !bit(tree, node + parents.len()) {
            let i = parents.len();
            let label = *labels.get(i).ok_or(Shape)?;
            if i > start && label <= labels[i - 1] {
                return Err(Shape);
            }
            parents.push(node as u32);
        }
        if !bit(leaves, node) {
            if start == parents.len() {
                return Err(Shape);
            }
            continue;
        }
        let mut key = Vec::new();
        let mut cursor = node;
        while cursor != 0 {
            if key.len() == 255 {
                return Err(Shape);
            }
            key.push(labels[cursor - 1]);
            cursor = parents[cursor - 1] as usize;
        }
        budget = budget.checked_sub(key.len()).ok_or(Shape)?;
        let suffix = key.starts_with(b"+.");
        let unsupported = || {
            provider_entry_failure(
                EntryFailure::UnsupportedPattern,
                ClassicalKind::Domain,
                rules.len() + 1,
                0,
            )
        };
        if suffix {
            // A lone +. terminal comes from .host (subdomains ONLY).
            // ZRS suffix also accepts the apex, so require its exact terminal.
            let dot = parents[node - 1] as usize;
            if !bit(leaves, parents[dot - 1] as usize) {
                return Err(unsupported());
            }
            key.drain(..2);
        } else {
            names += 1;
            if names > count || names > MAX_NAMES {
                return Err(Shape);
            }
        }
        let domain = String::from_utf8(key).map_err(|_| Shape)?;
        if domain.is_empty()
            || domain.len() > 253
            || domain.chars().any(|c| c.is_control() || c.is_whitespace())
        {
            return Err(Shape);
        }
        if !domain.bytes().all(|b| {
            b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'-' | b'_')
        }) {
            return Err(unsupported());
        }
        if domain.split('.').any(|s| s.is_empty() || s.len() > 63) {
            return Err(Shape);
        }
        rules.push(if suffix {
            Rule::DomainSuffix(domain)
        } else {
            Rule::DomainExact(domain)
        });
    }
    if parents.len() != edges || names == 0 {
        return Err(Shape);
    }
    Ok(RuleSet::new(rules))
}

#[cfg(test)]
mod tests;
