mod application;

use super::{directory::Registration, Result, MAX_PACKAGE_BYTES};
use crate::contract::{sha256, Component, Manifest, Target};
use base64::{engine::general_purpose::STANDARD, Engine};
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub use application::{
    sign_application, sign_application_with_registration, ApplicationComponent,
    ApplicationManifest, ApplicationPage, ApplicationWidget, FileDigest,
};
const DOMAIN_V1: &[u8] = b"znet-sink.plugin-package.v1\0";
const DOMAIN_V2: &[u8] = b"znet-sink.plugin-package.v2\0";
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Envelope {
    pub format: String,
    /// A self-contained publisher declaration for explicit local installation.
    /// Marketplace installation still uses the registry as its trust root.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub registration: Option<Registration>,
    pub payload: String,
    pub signature: String,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Payload {
    pub schema_version: u32,
    pub host: String,
    pub plugin_id: String,
    pub version: String,
    pub components: Vec<SourceComponent>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pages: Vec<SourcePage>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub widgets: Vec<SourceWidget>,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceComponent {
    pub manifest: Manifest,
    pub source: String,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourcePage {
    pub id: String,
    pub title: String,
    pub kind: PageKind,
    pub html: String,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PageKind {
    Management,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceWidget {
    pub id: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    pub component_id: String,
    pub action: String,
    #[serde(default)]
    pub span: znet_sink_plugin_sdk::PluginWidgetSpan,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refresh_interval_seconds: Option<u64>,
}
#[derive(Clone, Debug)]
pub struct VerifiedWidget {
    pub id: String,
    pub title: String,
    pub description: String,
    pub component_id: String,
    pub action: String,
    pub span: znet_sink_plugin_sdk::PluginWidgetSpan,
    pub refresh_interval_seconds: Option<u64>,
}
#[derive(Clone)]
pub struct VerifiedPage {
    pub id: String,
    pub title: String,
    pub kind: PageKind,
    pub html: String,
    pub styles: Vec<String>,
    pub scripts: Vec<String>,
}
pub struct VerifiedPackage {
    pub id: String,
    pub version: String,
    pub digest: String,
    pub components: Vec<Component>,
    pub pages: Vec<VerifiedPage>,
    pub widgets: Vec<VerifiedWidget>,
    /// Signed application files other than component/page entrypoints. Legacy packages
    /// leave this empty. Runtime consumers must still apply capability checks.
    pub resources: BTreeMap<String, Vec<u8>>,
}

/// Author-side packaging. The private seed is never part of a package or directory.
pub fn sign(payload: &[u8], seed: &[u8; 32]) -> Result<Vec<u8>> {
    if payload.len() > 2 * 1024 * 1024 {
        return Err("payload exceeds limit".into());
    }
    let _: Payload = serde_json::from_slice(payload)?;
    let key = SigningKey::from_bytes(seed);
    let mut message = DOMAIN_V1.to_vec();
    message.extend_from_slice(payload);
    Ok(serde_json::to_vec(&Envelope {
        format: "znet-sink.plugin-package.v1".into(),
        registration: None,
        payload: STANDARD.encode(payload),
        signature: STANDARD.encode(key.sign(&message).to_bytes()),
    })?)
}

/// Author-side packaging for a package that can be installed without a
/// marketplace listing. The signed registration is shown to the user as a
/// first-use trust decision; it does not create a marketplace registration.
pub fn sign_with_registration(
    payload: &[u8],
    seed: &[u8; 32],
    registration: Registration,
) -> Result<Vec<u8>> {
    if payload.len() > 2 * 1024 * 1024 {
        return Err("payload exceeds limit".into());
    }
    let parsed: Payload = serde_json::from_slice(payload)?;
    registration.validate()?;
    let key = SigningKey::from_bytes(seed);
    if parsed.plugin_id != registration.id
        || STANDARD.decode(&registration.publisher.public_key)? != key.verifying_key().to_bytes()
    {
        return Err("package registration does not match payload or signing key".into());
    }
    let registration_bytes = serde_json::to_vec(&registration)?;
    let mut message = DOMAIN_V2.to_vec();
    message.extend_from_slice(&registration_bytes);
    message.push(0);
    message.extend_from_slice(payload);
    Ok(serde_json::to_vec(&Envelope {
        format: "znet-sink.plugin-package.v2".into(),
        registration: Some(registration),
        payload: STANDARD.encode(payload),
        signature: STANDARD.encode(key.sign(&message).to_bytes()),
    })?)
}

pub fn embedded_registration(bytes: &[u8]) -> Result<Option<Registration>> {
    if bytes.len() > MAX_PACKAGE_BYTES {
        return Err("package exceeds limit".into());
    }
    if application::is_application(bytes) {
        return application::embedded_registration(bytes);
    }
    let envelope: Envelope = serde_json::from_slice(bytes)?;
    match envelope.format.as_str() {
        "znet-sink.plugin-package.v1" if envelope.registration.is_none() => Ok(None),
        "znet-sink.plugin-package.v2" => envelope
            .registration
            .map(Some)
            .ok_or_else(|| "package has no embedded publisher registration".into()),
        _ => Err("unsupported package format".into()),
    }
}

/// Read only the package identity needed to select a trust root. This does not
/// authenticate the package; callers must always follow it with `verify` or
/// `verify_local` before using any package content.
pub fn package_id(bytes: &[u8]) -> Result<String> {
    if bytes.len() > MAX_PACKAGE_BYTES {
        return Err("package exceeds limit".into());
    }
    if application::is_application(bytes) {
        return application::package_id(bytes);
    }
    let envelope: Envelope = serde_json::from_slice(bytes)?;
    let payload = STANDARD.decode(envelope.payload)?;
    if payload.len() > 2 * 1024 * 1024 {
        return Err("payload exceeds limit".into());
    }
    Ok(serde_json::from_slice::<Payload>(&payload)?.plugin_id)
}

pub fn verify(bytes: &[u8], registration: &Registration) -> Result<VerifiedPackage> {
    verify_with_policy(bytes, registration, true)
}

/// Read the declared signature for comparison with release metadata. This is
/// not authentication; the package must still pass `verify` before use.
pub(super) fn signature(bytes: &[u8]) -> Result<String> {
    if bytes.len() > MAX_PACKAGE_BYTES {
        return Err("package exceeds limit".into());
    }
    if application::is_application(bytes) {
        return application::signature(bytes);
    }
    Ok(serde_json::from_slice::<Envelope>(bytes)?.signature)
}

/// Verify a package selected directly by the user. Publisher identity and the
/// signature are still mandatory, while marketplace capability/surface
/// ceilings do not apply to this explicit local trust path.
pub fn verify_local(bytes: &[u8], registration: &Registration) -> Result<VerifiedPackage> {
    verify_with_policy(bytes, registration, false)
}

fn verify_with_policy(
    bytes: &[u8],
    registration: &Registration,
    enforce_marketplace_ceiling: bool,
) -> Result<VerifiedPackage> {
    registration.validate()?;
    if bytes.len() > MAX_PACKAGE_BYTES {
        return Err("package exceeds limit".into());
    }
    if application::is_application(bytes) {
        return application::verify(bytes, registration, enforce_marketplace_ceiling);
    }
    let envelope: Envelope = serde_json::from_slice(bytes)?;
    let payload = STANDARD.decode(envelope.payload)?;
    if payload.len() > 2 * 1024 * 1024 {
        return Err("payload exceeds limit".into());
    }
    let public_key: [u8; 32] = STANDARD
        .decode(&registration.publisher.public_key)?
        .try_into()
        .map_err(|_| "invalid key")?;
    let signature = Signature::from_slice(&STANDARD.decode(envelope.signature)?)?;
    let mut message = match envelope.format.as_str() {
        "znet-sink.plugin-package.v1" if envelope.registration.is_none() => DOMAIN_V1.to_vec(),
        "znet-sink.plugin-package.v2" => {
            let embedded = envelope
                .registration
                .as_ref()
                .ok_or("package has no embedded publisher registration")?;
            embedded.validate()?;
            if embedded.id != registration.id
                || embedded.publisher.public_key != registration.publisher.public_key
            {
                return Err("package embedded publisher identity mismatch".into());
            }
            let mut message = DOMAIN_V2.to_vec();
            message.extend_from_slice(&serde_json::to_vec(embedded)?);
            message.push(0);
            message
        }
        _ => return Err("unsupported package format".into()),
    };
    message.extend_from_slice(&payload);
    VerifyingKey::from_bytes(&public_key)?.verify_strict(&message, &signature)?;
    let payload: Payload = serde_json::from_slice(&payload)?;
    verify_payload(
        payload,
        registration,
        enforce_marketplace_ceiling,
        sha256(bytes),
        BTreeMap::new(),
        BTreeMap::new(),
    )
}

pub(super) fn verify_payload(
    payload: Payload,
    registration: &Registration,
    enforce_marketplace_ceiling: bool,
    digest: String,
    resources: BTreeMap<String, Vec<u8>>,
    application_modules: BTreeMap<String, (String, BTreeMap<String, String>)>,
) -> Result<VerifiedPackage> {
    if payload.schema_version != 1
        || payload.host != "znet-sink"
        || payload.plugin_id != registration.id
        || payload.components.is_empty()
        || payload.components.len() > 8
    {
        return Err("package identity or component count invalid".into());
    }
    let mut ids = BTreeSet::new();
    let mut components = Vec::new();
    for source in payload.components {
        let m = &source.manifest;
        if m.plugin_id != payload.plugin_id
            || m.version != payload.version
            || !ids.insert(m.component_id.clone())
        {
            return Err("component identity mismatch".into());
        }
        for permission in m.required.iter().chain(&m.optional) {
            let name = serde_json::to_value(permission.capability)?;
            if enforce_marketplace_ceiling
                && !registration
                    .capabilities
                    .iter()
                    .any(|c| Some(c.as_str()) == name.as_str())
            {
                return Err("package exceeds registered capability ceiling".into());
            }
        }
        let manifest_bytes = serde_json::to_vec(m)?;
        components.push(
            if let Some((entry, modules)) = application_modules.get(&m.component_id) {
                Component::load_application(
                    &manifest_bytes,
                    &source.source,
                    entry.clone(),
                    modules.clone(),
                )?
            } else {
                Component::load(&manifest_bytes, &source.source)?
            },
        );
    }
    if payload.pages.len() > 4
        || (enforce_marketplace_ceiling
            && !payload.pages.is_empty()
            && !registration
                .surfaces
                .iter()
                .any(|surface| surface == "znet-sink.ui.management.v1"))
    {
        return Err("package page exceeds registered surface ceiling".into());
    }
    let mut page_ids = BTreeSet::new();
    let mut pages = Vec::new();
    for page in payload.pages {
        if page.id.is_empty()
            || page.id.len() > 80
            || !page
                .id
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte))
            || !page_ids.insert(page.id.clone())
            || page.title.is_empty()
            || page.title.len() > 80
            || page.html.is_empty()
            || page.html.len() > 512 * 1024
        {
            return Err("invalid plugin page".into());
        }
        pages.push(VerifiedPage {
            id: page.id,
            title: page.title,
            kind: page.kind,
            html: page.html,
            styles: Vec::new(),
            scripts: Vec::new(),
        });
    }
    if payload.widgets.len() > 4
        || (enforce_marketplace_ceiling
            && !payload.widgets.is_empty()
            && !registration
                .surfaces
                .iter()
                .any(|surface| surface == "znet-sink.ui.widget.v1"))
    {
        return Err("package widget exceeds registered surface ceiling".into());
    }
    let mut widget_ids = BTreeSet::new();
    let mut widgets = Vec::new();
    for widget in payload.widgets {
        if widget.id.is_empty()
            || widget.id.len() > 80
            || !widget
                .id
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte))
            || !widget_ids.insert(widget.id.clone())
            || widget.title.trim().is_empty()
            || widget.title.chars().count() > 80
            || widget.description.chars().count() > 160
            || !ids.contains(&widget.component_id)
            || widget.action.is_empty()
            || widget.action.len() > 128
            || !widget
                .action
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte))
            || widget
                .refresh_interval_seconds
                .is_some_and(|secs| !(10..=3600).contains(&secs))
        {
            return Err("invalid plugin widget".into());
        }
        widgets.push(VerifiedWidget {
            id: widget.id,
            title: widget.title.trim().to_owned(),
            description: widget.description.trim().to_owned(),
            component_id: widget.component_id,
            action: widget.action,
            span: widget.span,
            refresh_interval_seconds: widget.refresh_interval_seconds,
        });
    }
    Ok(VerifiedPackage {
        id: payload.plugin_id,
        version: payload.version,
        digest,
        components,
        pages,
        widgets,
        resources,
    })
}
impl VerifiedPackage {
    /// Package installation requires at least one usable device component. Each execution rechecks isolation.
    pub fn compatible(&self, target: &Target, version: &str) -> Result<()> {
        if self
            .components
            .iter()
            .any(|c| c.compatible_device(target, version).is_ok())
        {
            Ok(())
        } else {
            Err("no component supports this device and host version".into())
        }
    }
}
