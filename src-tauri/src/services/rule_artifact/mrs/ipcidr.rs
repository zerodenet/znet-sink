//! Mihomo v1.19.12 component/cidr/ipcidr_set_bin.go: inclusive As16 pairs.
use super::{number, Budget, Rule, RuleFailure, RuleSet, Shape};
use ipnet::{Ipv4Subnets, Ipv6Subnets};
use std::net::{IpAddr, Ipv6Addr};

#[cfg(test)]
mod tests;

// Independent of compressed size, range count and the untrusted insertion count.
const MAX_CIDRS: usize = 256 * 1024;

fn endpoint(bytes: &[u8]) -> Result<IpAddr, RuleFailure> {
    let addr: [u8; 16] = bytes.try_into().map_err(|_| Shape)?;
    // Go Addr.Unmap: only ::ffff:0:0/96, never IPv4-compatible ::x.y.z.w.
    Ok(IpAddr::V6(Ipv6Addr::from(addr)).to_canonical())
}

pub(super) fn ranges(mut bytes: &[u8], insertions: usize) -> Result<RuleSet, RuleFailure> {
    let count = number(&mut bytes)?;
    if count == 0 || count > insertions || count.checked_mul(32) != Some(bytes.len()) {
        return Err(Shape);
    }
    if count > MAX_CIDRS {
        return Err(Budget);
    }
    let mut rules = Vec::with_capacity(count.min(4096).next_power_of_two());
    let mut last = None;
    for pair in bytes.chunks_exact(32) {
        let from = endpoint(&pair[..16])?;
        let to = endpoint(&pair[16..])?;
        // netip sorts IPv4 before IPv6, not by the raw As16 bytes. The reader
        // does not re-merge unsorted or overlapping input; don't repair it.
        if from > to || last.is_some_and(|end| end >= from) {
            return Err(Shape);
        }
        last = Some(to);
        // ipnet 2.12.0 saturates the inclusive length at MAX, so min_prefix=0
        // could widen [1, MAX] or [0, MAX-1] to /0. A /1 floor is exact even
        // for the full space: the existing compiler merges its two halves.
        match (from, to) {
            (IpAddr::V4(a), IpAddr::V4(b)) => {
                append(&mut rules, Ipv4Subnets::new(a, b, 1).map(Rule::Ipv4Cidr))?
            }
            (IpAddr::V6(a), IpAddr::V6(b)) => {
                append(&mut rules, Ipv6Subnets::new(a, b, 1).map(Rule::Ipv6Cidr))?
            }
            _ => return Err(Shape),
        }
    }
    Ok(RuleSet::new(rules))
}

fn append(out: &mut Vec<Rule>, cover: impl Iterator<Item = Rule>) -> Result<(), RuleFailure> {
    for cidr in cover {
        if out.len() == MAX_CIDRS {
            return Err(Budget);
        }
        out.push(cidr);
    }
    Ok(())
}
