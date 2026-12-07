use crate::models::app_config::AppConfig;

pub(super) struct Effects {
    pub restart: bool,
    pub core_restart: bool,
    pub recompose: bool,
    pub retarget_proxy: bool,
}

impl Effects {
    pub(super) fn runtime_action(&self, has_active_profile: bool) -> (bool, bool) {
        if has_active_profile {
            (self.restart, self.recompose)
        } else {
            (self.core_restart, false)
        }
    }
}

pub(super) fn between(old: &AppConfig, next: &AppConfig) -> Effects {
    let endpoint = old.local_proxy.host != next.local_proxy.host
        || old.local_proxy.port != next.local_proxy.port;
    let local = old.profile_edits != next.profile_edits || old.client_edits != next.client_edits;
    let changed = |prefix: &str| {
        let global = old
            .client_edits
            .iter()
            .chain(next.client_edits.iter())
            .any(|edits| {
                edits
                    .keys()
                    .filter(|key| key.starts_with(prefix))
                    .any(|key| {
                        old.client_edits.as_ref().and_then(|v| v.get(key))
                            != next.client_edits.as_ref().and_then(|v| v.get(key))
                    })
            });
        global
            || old
                .profile_edits
                .iter()
                .chain(next.profile_edits.iter())
                .any(|(id, edits)| {
                    edits
                        .keys()
                        .filter(|key| key.starts_with(prefix))
                        .any(|key| {
                            old.profile_edits.get(id).and_then(|v| v.get(key))
                                != next.profile_edits.get(id).and_then(|v| v.get(key))
                        })
                })
    };
    let capture_changed = changed("tun.") || changed("dns") || changed("bypass");
    let proxy_changed = changed("localProxy.") || changed("bypass");
    let precedence = old.overrides != next.overrides;
    let core_restart = old.core.executable_path != next.core.executable_path
        || old.core.socket != next.core.socket
        || old.core.working_dir != next.core.working_dir
        || old.core.config_path != next.core.config_path;
    Effects {
        restart: capture_changed
            || precedence
            || core_restart
            || (old.bypass != next.bypass
                && crate::services::bypass::network_rules_changed(old, next)),
        core_restart,
        recompose: local
            || endpoint
            || old.url_test != next.url_test
            || old.routing != next.routing
            || old.bypass != next.bypass,
        retarget_proxy: proxy_changed
            || precedence
            || endpoint
            || old.local_proxy.bypass != next.local_proxy.bypass,
    }
}

#[cfg(test)]
#[path = "effects_tests.rs"]
mod tests;
