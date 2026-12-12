//! Per-configuration synchronization gate and cancellation generation registry.
//!
//! Guarantees:
//! - Only one sync/refresh runs at a time per `proxy_config_id` (different
//!   configs can refresh independently without blocking each other or reads).
//! - Deleting a configuration or detaching its subscription immediately bumps
//!   its generation without waiting for slow network downloads.
//! - When an in-flight download finishes after delete/detach, `is_valid(&token)`
//!   returns `false` and the result is discarded cleanly (never resurrecting a
//!   deleted configuration).

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct Entry {
    generation: u64,
    in_flight_generation: Option<u64>,
}

#[derive(Clone, Default)]
pub struct ConfigSyncRegistry {
    inner: Arc<Mutex<HashMap<String, Entry>>>,
}

pub struct SyncToken {
    registry: ConfigSyncRegistry,
    config_id: String,
    generation: u64,
}

impl SyncToken {
    pub fn config_id(&self) -> &str {
        &self.config_id
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn is_valid(&self) -> bool {
        self.registry.is_valid(&self.config_id, self.generation)
    }
}

impl Drop for SyncToken {
    fn drop(&mut self) {
        let mut map = self
            .registry
            .inner
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if let Some(entry) = map.get_mut(&self.config_id) {
            if entry.in_flight_generation == Some(self.generation) {
                entry.in_flight_generation = None;
            }
        }
    }
}

impl ConfigSyncRegistry {
    /// Attempt to start an in-flight sync for `config_id`.
    /// Returns `None` if a sync for the same `config_id` is already active.
    pub fn try_begin(&self, config_id: &str) -> Option<SyncToken> {
        let mut map = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let entry = map.entry(config_id.to_string()).or_default();
        if entry.in_flight_generation.is_some() {
            return None;
        }
        entry.generation = entry.generation.saturating_add(1);
        let gen = entry.generation;
        entry.in_flight_generation = Some(gen);
        Some(SyncToken {
            registry: self.clone(),
            config_id: config_id.to_string(),
            generation: gen,
        })
    }

    pub fn is_in_flight(&self, config_id: &str) -> bool {
        let map = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        map.get(config_id)
            .is_some_and(|e| e.in_flight_generation.is_some())
    }

    /// Immediately invalidate any active sync for `config_id` (used on delete
    /// or detach_subscription). Does not block on in-flight HTTP I/O.
    pub fn cancel(&self, config_id: &str) {
        let mut map = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let entry = map.entry(config_id.to_string()).or_default();
        entry.generation = entry.generation.saturating_add(1);
        entry.in_flight_generation = None;
    }

    pub fn is_valid(&self, config_id: &str, generation: u64) -> bool {
        let map = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        map.get(config_id).is_some_and(|e| {
            e.generation == generation && e.in_flight_generation == Some(generation)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::ConfigSyncRegistry;

    #[test]
    fn cancel_invalidates_in_flight_token_and_prevents_resurrection() {
        let registry = ConfigSyncRegistry::default();
        let token = registry.try_begin("cfg-1").expect("first sync starts");
        assert!(token.is_valid());
        assert!(registry.try_begin("cfg-1").is_none());

        // Delete happens while download is in flight.
        registry.cancel("cfg-1");
        assert!(!token.is_valid());
        assert!(!registry.is_in_flight("cfg-1"));

        // Dropping stale token must not disturb a subsequent sync.
        let token2 = registry.try_begin("cfg-1").expect("new sync starts");
        drop(token);
        assert!(token2.is_valid());
    }
}
