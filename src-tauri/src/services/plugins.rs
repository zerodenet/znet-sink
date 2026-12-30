//! Component owner. Verified material only; guest IO stays in capability executors.
#[cfg(any(target_os = "android", test))]
pub(crate) mod background;
mod callback;
mod configuration;
mod discovery;
mod io;
mod local_state;
mod model;
pub(crate) mod namespace;
pub(crate) mod native_install;
#[cfg(any(debug_assertions, test))]
mod native_smoke;
pub(crate) mod notification;
mod operations;
pub(crate) mod page_channel;
mod platform;
#[cfg(any(target_os = "android", target_os = "ios"))]
pub(crate) use platform::{recheck_native, resume_native, shutdown_native, suspend_native};
mod scheduler;
pub(crate) mod sdk;
mod sensitive;
pub(crate) mod uninstall;
mod vault;
use crate::errors::{AppError, AppResult};
use base64::{engine::general_purpose::STANDARD, Engine};
pub use model::{
    ComponentView, InstallReview, PageView, PermissionChangeView, PermissionView, Review, Snapshot,
    WidgetView,
};
#[cfg(not(any(target_os = "android", target_os = "ios")))]
pub(crate) use scheduler::spawn as spawn_scheduler;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    sync::{Arc, Mutex},
};
use znet_client_core::capability::{Manager, Permission};
#[cfg(test)]
use znet_plugin_sandbox::contract::Capability;
use znet_plugin_sandbox::{
    contract::{Component, Isolation, Request, Target},
    distribution::{
        directory::{Directory, Registration},
        package::{VerifiedPage, VerifiedWidget},
        store::Store,
    },
    policy::Authority,
};
#[derive(Default)]
pub struct Host {
    #[cfg(test)]
    root: Option<std::path::PathBuf>,
    // Serialize installation/catalog changes, never held during VM execution.
    operation: Mutex<()>,
    executor: Mutex<znet_plugin_sandbox::runtime::Executor>,
    platform: platform::Context,
    restore: Mutex<()>,
    state: Mutex<State>,
    notification_times: Mutex<BTreeMap<String, std::collections::VecDeque<u64>>>,
    log_times: Mutex<BTreeMap<String, std::collections::VecDeque<u64>>>,
    callbacks: callback::Store,
    sensitive: sensitive::Store,
    page_documents: page_channel::Store,
    uninstalls: uninstall::Owner,
    native_installs: native_install::Plans,
    startup_dispatched: std::sync::atomic::AtomicBool,
    native_vault: Mutex<Option<vault::KeyReader>>,
    scheduler: Arc<scheduler::Owner>,
}
#[derive(Default)]
struct State {
    directory: Option<Directory>,
    loaded: BTreeMap<String, Loaded>,
    pages: BTreeMap<String, BTreeMap<String, VerifiedPage>>,
    widgets: BTreeMap<String, BTreeMap<String, VerifiedWidget>>,
    notices: Vec<String>,
}
struct Loaded {
    installation_generation: u64,
    icon_png: Option<String>,
    component: Arc<Component>,
    authority: Option<Authority>,
    name: String,
    description: String,
    publisher: String,
    publisher_fingerprint: String,
    repository: String,
    homepage: Option<String>,
    documentation: Option<String>,
    license: String,
    surfaces: Vec<String>,
    blocked: Option<String>,
    configuration: BTreeMap<String, String>,
    consent: local_state::ComponentConsent,
    permission_review_required: bool,
}
fn publisher_fingerprint(registration: &Registration) -> AppResult<String> {
    let key = STANDARD
        .decode(&registration.publisher.public_key)
        .map_err(io::failure)?;
    Ok(format!("{:x}", Sha256::digest(key)))
}
fn permission(request: &Request) -> Permission {
    Permission::new(request.capability.as_str(), &request.scope)
}
fn stale() -> AppError {
    AppError::invalid_argument("插件状态或授权已变化，请重新检查并确认权限")
}
fn ensure_newer(store: &Store, registration: &Registration, candidate: &str) -> AppResult<()> {
    if !store
        .list()
        .map_err(io::failure)?
        .contains(&registration.id)
    {
        return Ok(());
    }
    let current = store.current(registration).map_err(io::failure)?;
    if semver::Version::parse(candidate).map_err(io::failure)?
        <= semver::Version::parse(&current.version).map_err(io::failure)?
    {
        return Err(AppError::invalid_argument(format!(
            "当前已安装 {}，所选版本 {} 不是更新版本；如需回退，请先卸载当前插件",
            current.version, candidate
        )));
    }
    Ok(())
}
impl Host {
    fn supported(&self, request: &Request) -> bool {
        request.capability.accepts_scope(&request.scope)
            && self.platform.unsupported_reason(request).is_none()
    }
    fn root(&self) -> AppResult<PathBuf> {
        #[cfg(test)]
        if let Some(root) = &self.root {
            return Ok(root.clone());
        }
        io::plugin_root()
    }
    fn store(&self) -> AppResult<Store> {
        Store::new(self.root()?).map_err(io::failure)
    }
    pub fn snapshot(&self, manager: &Manager) -> Snapshot {
        self.restore_cached(manager);
        let state = self.state.lock().unwrap();
        let policies = manager.component_snapshots();
        Snapshot {
            platform: self.platform.snapshot(),
            checked: state.directory.is_some(),
            notices: state.notices.clone(),
            pages: state
                .pages
                .iter()
                .flat_map(|(plugin_id, pages)| {
                    pages.values().map(|page| PageView {
                        plugin_id: plugin_id.clone(),
                        id: page.id.clone(),
                        title: page.title.clone(),
                        kind: page.kind,
                    })
                })
                .collect(),
            widgets: {
                let loaded_map = &state.loaded;
                let policies_ref = &policies;
                state
                    .widgets
                    .iter()
                    .flat_map(move |(plugin_id, widgets)| {
                        widgets.values().filter_map(move |widget| {
                            let key = format!("{plugin_id}/{}", widget.component_id);
                            let loaded = loaded_map.get(&key)?;
                            let enabled = policies_ref.iter().any(|p| {
                                p.key == key && p.identity == loaded.component.digest() && p.enabled
                            });
                            if !enabled || loaded.blocked.is_some() {
                                return None;
                            }
                            Some(WidgetView {
                                plugin_id: plugin_id.clone(),
                                plugin_name: loaded.name.clone(),
                                id: widget.id.clone(),
                                title: widget.title.clone(),
                                description: widget.description.clone(),
                                component_id: widget.component_id.clone(),
                                span: widget.span,
                                refresh_interval_seconds: widget.refresh_interval_seconds,
                            })
                        })
                    })
                    .collect()
            },
            components: state
                .loaded
                .iter()
                .map(|(key, loaded)| {
                    let manifest = loaded.component.manifest();
                    let policy = policies
                        .iter()
                        .find(|p| p.key == *key && p.identity == loaded.component.digest());
                    let configuration = manifest.configuration.as_ref().map(|schema| {
                        let mut values = schema.defaults();
                        values.extend(loaded.configuration.clone());
                        let configured = schema.validate_values(&values).is_ok();
                        model::ConfigurationView {
                            schema: schema.clone(),
                            values,
                            configured,
                        }
                    });
                    ComponentView {
                        plugin_id: manifest.plugin_id.clone(),
                        name: loaded.name.clone(),
                        icon_png: loaded.icon_png.clone(),
                        description: loaded.description.clone(),
                        component_id: manifest.component_id.clone(),
                        version: manifest.version.clone(),
                        publisher: loaded.publisher.clone(),
                        repository: loaded.repository.clone(),
                        homepage: loaded.homepage.clone(),
                        documentation: loaded.documentation.clone(),
                        license: loaded.license.clone(),
                        surfaces: loaded.surfaces.clone(),
                        review: policy.map(|p| Review {
                            key: key.clone(),
                            identity: p.identity.clone(),
                            registration: p.registration,
                            revision: p.revision,
                            host_generation: self.platform.review_generation(),
                        }),
                        permissions: manifest
                            .required
                            .iter()
                            .chain(&manifest.optional)
                            .map(|request| PermissionView {
                                request: request.clone(),
                                required: manifest.required.contains(request),
                                supported: self.supported(request),
                                unsupported_reason: self.platform.unsupported_reason(request),
                                granted: loaded.consent.grants.contains(request),
                            })
                            .collect(),
                        enabled: policy.is_some_and(|p| p.enabled),
                        permission_review_required: loaded.permission_review_required,
                        running: policy.is_some_and(|p| p.running),
                        blocked: loaded.blocked.clone(),
                        configuration,
                    }
                })
                .collect(),
        }
    }
    fn restore_cached(&self, manager: &Manager) {
        // A verified in-memory catalog needs no disk reservation. In-flight
        // native SDK IO may hold that reservation and must not freeze readers.
        if self.state.lock().unwrap().directory.is_some() {
            return;
        }
        let Ok(root) = self.root() else {
            return;
        };
        // Reserve before restore mutex: normal operations call snapshot while
        // holding the root guard, so reverse ordering could deadlock.
        let Ok(_root_guard) = uninstall::storage::RootGuard::acquire(&root) else {
            return;
        };
        let _restore = self.restore.lock().unwrap();
        if self.state.lock().unwrap().directory.is_some() {
            return;
        }
        let Ok(root) = self.root() else {
            return;
        };
        let Ok(directory) = local_state::load_directory(&root) else {
            return;
        };
        let Ok(Some(directory)) = local_state::effective_directory(&root, directory) else {
            return;
        };
        let Ok(store) = self.store() else {
            return;
        };
        self.state.lock().unwrap().directory = Some(directory);
        if self.rescan(manager, &store).is_err() {
            self.retire_loaded(manager);
        }
    }
    fn retire_loaded(&self, manager: &Manager) {
        let mut state = self.state.lock().unwrap();
        for key in state.loaded.keys() {
            manager.remove_component(key);
        }
        state.loaded.clear();
        state.pages.clear();
        state.widgets.clear();
        state.directory = None;
    }
    fn checked_rescan(&self, manager: &Manager) -> AppResult<()> {
        let result = io::manage(manager, || self.rescan(manager, &self.store()?));
        if result.is_err() {
            self.retire_loaded(manager);
        }
        result
    }
    fn rescan(&self, manager: &Manager, store: &Store) -> AppResult<()> {
        let mut state = self.state.lock().unwrap();
        let Some(directory) = &state.directory else {
            return Err(stale());
        };
        let ids = match store.list() {
            Ok(ids) => ids,
            Err(error) => {
                drop(state);
                self.retire_loaded(manager);
                return Err(io::failure(error));
            }
        };
        let mut next = BTreeMap::new();
        let mut next_pages = BTreeMap::new();
        let mut next_widgets = BTreeMap::new();
        let mut notices = Vec::new();
        for id in ids {
            if self.uninstall_available(&id).is_err() {
                notices.push("原插件卸载尚未解决，组件保持停用；请查看卸载记录".into());
                continue;
            }
            let package = directory.find(&id).and_then(|registration| {
                store
                    .review_uninstall(registration)
                    .map(|(review, package)| {
                        (registration, review.installation_generation, package)
                    })
            });
            let (registration, installation_generation, package) = match package {
                Ok(value) => value,
                Err(_) => {
                    notices.push(format!(
                        "{}：未通过登记或签名校验，已停用",
                        id.chars().take(128).collect::<String>()
                    ));
                    continue;
                }
            };
            let publisher_fingerprint = publisher_fingerprint(registration)?;
            // Only the verified package supplies artwork, never an external URL.
            let icon_png = package
                .resources
                .get("ui/icon.png")
                .and_then(|data| plugin_icon(data));
            next_pages.insert(
                id.clone(),
                package
                    .pages
                    .into_iter()
                    .map(|page| (page.id.clone(), page))
                    .collect(),
            );
            next_widgets.insert(
                id.clone(),
                package
                    .widgets
                    .into_iter()
                    .map(|widget| (widget.id.clone(), widget))
                    .collect(),
            );
            for component in package.components {
                let manifest = component.manifest();
                let key = format!("{}/{}", manifest.plugin_id, manifest.component_id);
                if state
                    .loaded
                    .get(&key)
                    .is_some_and(|l| l.installation_generation != installation_generation)
                {
                    manager.remove_component(&key);
                }
                let configuration = configuration::values(&self.root()?, &key)?;
                let declaration: BTreeSet<_> = manifest
                    .required
                    .iter()
                    .chain(&manifest.optional)
                    .cloned()
                    .collect();
                let consent = local_state::restrict_consent(
                    &self.root()?,
                    &publisher_fingerprint,
                    &manifest.plugin_id,
                    &manifest.component_id,
                    &declaration,
                )?;
                let permission_expanded = (consent.enabled
                    || !consent.approved_declaration.is_empty())
                    && declaration
                        .difference(&consent.approved_declaration)
                        .next()
                        .is_some();
                let required_unapproved = manifest
                    .required
                    .iter()
                    .any(|request| !consent.grants.contains(request));
                let must_suspend = permission_expanded || (consent.enabled && required_unapproved);
                let blocked = if component
                    .compatible(
                        &self.platform.target()?,
                        env!("CARGO_PKG_VERSION"),
                        Isolation::Vm,
                    )
                    .is_err()
                {
                    Some("此组件不支持当前设备、客户端版本或运行方式".into())
                } else if let Some(reason) = self.platform.execution_restriction() {
                    Some(reason.into())
                } else if manifest.required.iter().any(|r| !self.supported(r)) {
                    Some("此组件需要客户端尚未开放的权限".into())
                } else {
                    None
                };
                let mut loaded = Loaded {
                    installation_generation,
                    component: Arc::new(component),
                    authority: None,
                    icon_png: icon_png.clone(),
                    name: registration.name.chars().take(128).collect(),
                    description: registration.description.chars().take(800).collect(),
                    publisher: registration.publisher.id.chars().take(128).collect(),
                    publisher_fingerprint: publisher_fingerprint.clone(),
                    repository: registration.repository.clone(),
                    homepage: registration.homepage.clone(),
                    documentation: registration.documentation.clone(),
                    license: registration.license.chars().take(80).collect(),
                    surfaces: registration.surfaces.clone(),
                    blocked,
                    configuration,
                    consent,
                    permission_review_required: permission_expanded || required_unapproved,
                };
                if must_suspend {
                    loaded.consent.enabled = false;
                    notices.push(format!(
                        "{}：新版本的权限需要重新确认，组件暂未启用",
                        registration.name.chars().take(128).collect::<String>()
                    ));
                }
                if loaded.blocked.is_none() {
                    let m = loaded.component.manifest();
                    let ceiling: BTreeSet<_> =
                        m.required.iter().chain(&m.optional).cloned().collect();
                    match Authority::admit_with_manager(&loaded.component, &ceiling, manager) {
                        Ok(authority) => {
                            loaded.authority = Some(authority);
                            if loaded.consent.enabled
                                && m.required
                                    .iter()
                                    .all(|request| loaded.consent.grants.contains(request))
                                && loaded.consent.grants.is_subset(&ceiling)
                            {
                                if let Some(review) = manager
                                    .component_snapshots()
                                    .into_iter()
                                    .find(|snapshot| snapshot.key == key)
                                {
                                    if manager
                                        .authorize_component_persistent(
                                            &review,
                                            loaded.consent.grants.iter().map(permission).collect(),
                                        )
                                        .is_err()
                                    {
                                        loaded.consent.enabled = false;
                                    }
                                }
                            }
                        }
                        Err(_) => {
                            loaded.blocked =
                                Some("旧组件仍在退出或客户端正在关闭，请稍后重新检查".into())
                        }
                    }
                }
                if loaded.blocked.is_some() {
                    manager.remove_component(&key);
                }
                next.insert(key, loaded);
            }
        }
        for key in state.loaded.keys() {
            if !next.contains_key(key) {
                manager.remove_component(key);
            }
        }
        state.loaded = next;
        state.pages = next_pages;
        state.widgets = next_widgets;
        state.notices = notices;
        Ok(())
    }
    pub fn page(&self, plugin_id: &str, page_id: &str) -> AppResult<String> {
        let state = self.state.lock().unwrap();
        if !state
            .loaded
            .values()
            .any(|loaded| loaded.component.manifest().plugin_id == plugin_id)
        {
            return Err(AppError::invalid_argument("插件未安装或尚未完成校验"));
        }
        state
            .pages
            .get(plugin_id)
            .and_then(|pages| pages.get(page_id))
            .map(render_page)
            .ok_or_else(|| AppError::invalid_argument("插件管理页面不存在"))
    }
    pub fn render_widget(
        &self,
        manager: &Manager,
        app: Option<tauri::AppHandle>,
        plugin_id: &str,
        widget_id: &str,
    ) -> AppResult<znet_plugin_sandbox::sdk::PluginWidgetData> {
        self.restore_cached(manager);
        let widget = {
            let state = self.state.lock().unwrap();
            let widget = state
                .widgets
                .get(plugin_id)
                .and_then(|widgets| widgets.get(widget_id))
                .cloned()
                .ok_or_else(|| AppError::invalid_argument("插件小组件未注册或不可用"))?;
            let key = format!("{plugin_id}/{}", widget.component_id);
            let loaded = state
                .loaded
                .get(&key)
                .ok_or_else(|| AppError::invalid_argument("插件组件未加载"))?;
            if loaded.blocked.is_some() {
                return Err(AppError::invalid_argument("插件组件当前不可用"));
            }
            let enabled = manager
                .component_snapshots()
                .into_iter()
                .any(|p| p.key == key && p.identity == loaded.component.digest() && p.enabled);
            if !enabled {
                return Err(AppError::invalid_argument("插件尚未启用，无法渲染小组件"));
            }
            widget
        };
        let raw = self.invoke(
            manager,
            app,
            plugin_id,
            &widget.component_id,
            widget.action.clone(),
            serde_json::json!({ "widgetId": widget.id }),
        )?;
        let data: znet_plugin_sandbox::sdk::PluginWidgetData = serde_json::from_value(raw)
            .map_err(|_| AppError::invalid_argument("插件小组件返回的数据不符合声明式结构要求"))?;
        let data = data.validate_and_clamp().map_err(|reason| {
            AppError::invalid_argument(format!("插件小组件数据无效：{reason}"))
        })?;
        if let Some(action) = &data.action {
            let has_page = self
                .state
                .lock()
                .unwrap()
                .pages
                .get(plugin_id)
                .is_some_and(|pages| pages.contains_key(&action.page_id));
            if !has_page {
                return Err(AppError::invalid_argument("插件小组件跳转目标页面不存在"));
            }
        }
        Ok(data)
    }
    fn current_review(
        &self,
        manager: &Manager,
        review: &Review,
    ) -> AppResult<znet_client_core::capability::ComponentSnapshot> {
        if review.host_generation != self.platform.review_generation() {
            return Err(stale());
        }
        manager
            .component_snapshots()
            .into_iter()
            .find(|p| {
                p.key == review.key
                    && p.identity == review.identity
                    && p.registration == review.registration
                    && p.revision == review.revision
                    && !p.retired
            })
            .ok_or_else(stale)
    }
}

// Bound both encoded and decoded size before passing optional artwork to the UI.
// Restrict ancillary chunks to small colour/physical metadata (no animation or text).
fn plugin_icon(bytes: &[u8]) -> Option<String> {
    if bytes.len() > 16 * 1024 || !bytes.starts_with(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR") {
        return None;
    }
    let side = u32::from_be_bytes(bytes.get(16..20)?.try_into().ok()?);
    if !(1..=128).contains(&side) || bytes.get(20..24)? != side.to_be_bytes() {
        return None;
    }
    let mut rest = bytes.get(33..)?;
    loop {
        let size = u32::from_be_bytes(rest.get(..4)?.try_into().ok()?) as usize;
        let kind = rest.get(4..8)?;
        rest = rest.get(size.checked_add(12)?..)?;
        match kind {
            b"IDAT" | b"PLTE" | b"tRNS" | b"sRGB" | b"gAMA" | b"cHRM" | b"pHYs" | b"sBIT" => {}
            b"IEND" if size == 0 && rest.is_empty() => break,
            _ => return None,
        }
    }
    tauri::image::Image::from_bytes(bytes).ok()?;
    Some(STANDARD.encode(bytes))
}

fn render_page(page: &VerifiedPage) -> String {
    let mut html = page.html.clone();
    let mut styles = String::new();
    for style in &page.styles {
        styles.push_str(&format!(
            "<link rel=\"stylesheet\" href=\"data:text/css;base64,{}\">",
            STANDARD.encode(style)
        ));
    }
    insert_before_end(&mut html, "head", &styles);
    let mut scripts = String::new();
    for script in &page.scripts {
        scripts.push_str(&format!(
            "<script src=\"data:text/javascript;base64,{}\"></script>",
            STANDARD.encode(script)
        ));
    }
    insert_before_end(&mut html, "body", &scripts);
    html
}

fn insert_before_end(html: &mut String, tag: &str, content: &str) {
    if content.is_empty() {
        return;
    }
    let closing = format!("</{tag}>");
    if let Some(index) = html.to_ascii_lowercase().rfind(&closing) {
        html.insert_str(index, content);
    } else {
        html.push_str(content);
    }
}
#[cfg(test)]
#[path = "plugins/tests.rs"]
mod tests;
