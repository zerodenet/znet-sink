//! Runtime registry for concrete [`KernelAdapter`] implementations.
//!
//! `AppState` owns a `KernelRegistry` initialized with the official [`ZeroAdapter`]
//! under `"zero"`. Additional kernels (future Mihomo / sing-box / Xray adapters,
//! or test/reference adapters) register under their own canonical ID.
//!
//! Resolving an unknown or unregistered kernel ID **always fails closed** with
//! `unsupported` and never silently falls back to Zero.

use std::collections::HashMap;
use std::sync::{Arc, RwLock};

use crate::errors::{AppError, AppResult};

use super::adapter::KernelAdapter;
use super::descriptor::{normalize_kernel_id, KernelDescriptor, DEFAULT_KERNEL_ID};
use super::zero::ZeroAdapter;

pub struct KernelRegistry {
    adapters: RwLock<HashMap<String, Arc<dyn KernelAdapter>>>,
}

impl Default for KernelRegistry {
    fn default() -> Self {
        Self::with_builtin_defaults()
    }
}

impl KernelRegistry {
    /// Create an empty registry (useful for isolated tests).
    pub fn empty() -> Self {
        Self {
            adapters: RwLock::new(HashMap::new()),
        }
    }

    /// Create a registry pre-populated with the built-in official kernels (Zero).
    pub fn with_builtin_defaults() -> Self {
        let registry = Self::empty();
        registry.register(Arc::new(ZeroAdapter::new()));
        registry
    }

    /// Register or replace a kernel adapter under its descriptor ID.
    pub fn register(&self, adapter: Arc<dyn KernelAdapter>) {
        let id = normalize_kernel_id(&adapter.descriptor().id);
        let mut guard = self
            .adapters
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.insert(id, adapter);
    }

    /// Resolve a registered kernel adapter by ID.
    ///
    /// Empty IDs default to `"zero"`. Any non-empty ID that is not registered
    /// fails closed with `unsupported` so business operations never silently
    /// execute against Zero when another kernel was selected.
    pub fn resolve(&self, kernel_id: &str) -> AppResult<Arc<dyn KernelAdapter>> {
        let normalized = normalize_kernel_id(kernel_id);
        let guard = self
            .adapters
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.get(&normalized).cloned().ok_or_else(|| {
            AppError::unsupported(format!(
                "当前未注册内核实现「{normalized}」（已注册：{}）",
                if guard.is_empty() {
                    "无".to_string()
                } else {
                    let mut ids: Vec<_> = guard.keys().cloned().collect();
                    ids.sort();
                    ids.join(", ")
                }
            ))
        })
    }

    /// Resolve the default built-in kernel (`"zero"`).
    pub fn resolve_default(&self) -> AppResult<Arc<dyn KernelAdapter>> {
        self.resolve(DEFAULT_KERNEL_ID)
    }

    /// List descriptors for all registered kernels in deterministic ID order.
    pub fn descriptors(&self) -> Vec<KernelDescriptor> {
        let guard = self
            .adapters
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let mut items: Vec<_> = guard.values().map(|adapter| adapter.descriptor()).collect();
        items.sort_by(|left, right| left.id.cmp(&right.id));
        items
    }

    /// Return whether a specific kernel ID is registered.
    pub fn contains(&self, kernel_id: &str) -> bool {
        let normalized = normalize_kernel_id(kernel_id);
        let guard = self
            .adapters
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.contains_key(&normalized)
    }
}
