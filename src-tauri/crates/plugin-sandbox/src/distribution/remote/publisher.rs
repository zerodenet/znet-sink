use super::super::marketplace::{validate_release, HostVersion, MarketplaceRelease};
use super::*;
use semver::Version;
use serde_json::Value;
use std::collections::BTreeSet;

#[derive(Deserialize)]
struct Source {
    tag: String,
    commit: String,
}
#[derive(Deserialize)]
struct Manifest {
    schema_version: u32,
    product_id: String,
    repository: String,
    publisher: super::super::directory::Publisher,
    source: Source,
    release: Publication,
}
#[derive(Deserialize)]
struct Publication {
    version: String,
    channel: String,
    published_at: String,
    notes_url: String,
    targets: Vec<Value>,
}

impl Remote<'_> {
    /// Resolve only the selected registration. Do not persist permissions from
    /// unselected releases, or use listing permissions as a runtime grant.
    pub fn resolve(&self, directory: &mut Directory, id: &str, tag: Option<&str>) -> Result<()> {
        if directory.snapshot_version.is_some() {
            return Ok(());
        }
        let reg = directory
            .plugins
            .iter_mut()
            .find(|p| p.id == id)
            .ok_or("plugin is not registered")?;
        reg.validate()?;
        let path = reg.repository_path()?;
        let url = format!("https://api.github.com/repos/{path}/releases?per_page=100");
        let published: Vec<Release> = serde_json::from_slice(&self.get(&url, 2 * 1024 * 1024)?)?;
        if published.len() > 100 {
            return Err("too many publisher releases".into());
        }
        let mut candidates = Vec::new();
        let mut seen = BTreeSet::new();
        for item in published {
            if item.draft
                || tag.is_some_and(|t| t != item.tag_name)
                || item.html_url != format!("{}/releases/tag/{}", reg.repository, item.tag_name)
            {
                continue;
            }
            let Some(version) = item
                .tag_name
                .strip_prefix('v')
                .and_then(|v| Version::parse(v).ok())
            else {
                continue;
            };
            let channel = match version.pre.as_str().split('.').next() {
                Some("") => "stable",
                Some("dev") => "dev",
                Some("rc") => "rc",
                _ => continue,
            };
            if item.prerelease != (channel != "stable") {
                continue;
            }
            let name = &reg.release_source.metadata_asset;
            let mut assets = item.assets.iter().filter(|a| a.name == *name);
            let Some(asset) = assets.next() else { continue };
            let expected = format!(
                "{}/releases/download/{}/{name}",
                reg.repository, item.tag_name
            );
            if assets.next().is_some()
                || asset.browser_download_url != expected
                || asset.size > 256 * 1024
                || asset.size == 0
            {
                continue;
            }
            if !seen.insert(version.clone()) {
                return Err("duplicate release version".into());
            }
            candidates.push((version, channel, expected, item.html_url));
        }
        candidates.sort_by(|a, b| b.0.cmp_precedence(&a.0));
        let current = Version::parse(&self.host_version)?;
        let mut channels = BTreeSet::new();
        let start = std::time::Instant::now();
        let mut records = Vec::new();
        for (version, channel, url, notes) in candidates {
            if channels.contains(channel) {
                continue;
            }
            if start.elapsed() > Duration::from_secs(30) {
                return Err("publisher discovery timed out".into());
            }
            let raw = self.get(&url, 256 * 1024)?;
            let Ok(record) = parse_manifest(&raw, reg, &version, channel, &notes, &current) else {
                continue;
            };
            let mut selected = reg.clone();
            selected.releases = vec![record.clone()];
            if self.releases(&selected)?.len() != 1 {
                continue;
            }
            channels.insert(channel);
            records.push(record);
        }
        if tag.is_some() {
            let record = records
                .first()
                .ok_or("selected release is unavailable or incompatible")?;
            reg.surfaces = record.surfaces.clone();
            reg.capabilities = record.capabilities.clone();
        }
        reg.releases = records;
        Ok(())
    }
}

fn parse_manifest(
    bytes: &[u8],
    reg: &Registration,
    version: &Version,
    channel: &str,
    notes: &str,
    current: &Version,
) -> Result<MarketplaceRelease> {
    let doc: Manifest = serde_json::from_slice(bytes)?;
    let publication = doc.release;
    if doc.schema_version != 1
        || reg.product_id.as_ref() != Some(&doc.product_id)
        || doc.repository != reg.repository
        || doc.publisher.id != reg.publisher.id
        || doc.publisher.public_key != reg.publisher.public_key
        || doc.source.tag != format!("v{version}")
        || doc.source.commit.len() != 40
        || !doc
            .source
            .commit
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        || publication.version != version.to_string()
        || publication.channel != channel
        || publication.notes_url != notes
        || publication.targets.len() > 2
    {
        return Err("publisher release identity mismatch".into());
    }
    let mut hosts = BTreeSet::new();
    let mut selected = None;
    for target in publication.targets {
        let host = target["host"].as_str().ok_or("missing host")?;
        if !matches!(host, "zboard" | "znet-sink") || !hosts.insert(host.to_owned()) {
            return Err("invalid release targets".into());
        }
        if host == "znet-sink" {
            selected = Some(target)
        }
    }
    let mut target = selected.ok_or("missing target")?;
    if target["package_id"] != reg.id
        || !serde_json::from_value::<HostVersion>(target["host_version"].clone())?
            .supports(current)?
        || target.get("api_version").is_some_and(|v| v != 1)
    {
        return Err("incompatible package".into());
    }
    let methods = target.get("requires_methods").cloned();
    target["version"] = publication.version.into();
    target["channel"] = publication.channel.into();
    target["published_at"] = publication.published_at.into();
    target["notes_url"] = publication.notes_url.into();
    let record: MarketplaceRelease = serde_json::from_value(target)?;
    record.check_requirements(methods)?;
    let mut boundary = reg.clone();
    boundary.capabilities = record.capabilities.clone();
    boundary.surfaces = record.surfaces.clone();
    validate_release(&boundary, &record)?;
    Ok(record)
}
