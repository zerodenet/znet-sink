# Architecture and ownership

Read the sections that match the boundaries affected by the change.

## Dependency boundaries

- UI components render state and submit intent through the application service interface. They do not parse runtime configuration, call the kernel directly, or apply OS network changes. Keep typed Tauri calls in the client service boundary; keep native commands as adapters to their owning services.
- The Rust host owns persistence, permissions, native side effects and runtime coordination. Keep platform-independent decisions out of shell, WebView and platform adapters. Do not create a second path for an operation already owned by a service.
- Plugins use scoped host capabilities. Visibility, a saved preference or a claimed plugin identity is not authorization. Do not bypass the existing capability owner to simplify a feature.

## Configuration and runtime

For desktop application settings, configurable pages, independent proxy configurations, and selection retention, follow the [application configuration standard](application-configuration.md).

| State | Authority | Rule |
| --- | --- | --- |
| Local UI preferences | The user on this client | Subscription and imported network data cannot set layout, mode, navigation or tool visibility. |
| Proxy configuration (`ProxyConfig`) | Independent per-config unit (ordinary, subscription-backed, or plugin-managed) | Validate at the import/sync boundary. Each `ProxyConfig` directly owns its content, route rules, rule-set declarations, selections, and optional `subscription` attribute; subscription refresh replaces content directly without an extra route overlay layer. |
| Application settings (`AppConfig`) | Global singleton on this client | Owns only client-level settings (`ui`, `startup`, `core`, `logs`, `update`, `system_proxy`, default `dns`, `user_endpoints`, `user_rule_sets`, `user_route_rules`) and `active_proxy_config_id`. Never stores per-profile business data, `profileEdits`, or `sourceDigest` route overlays. |
| Effective runtime state | The host (`compose` + `runtime_apply`) and the relevant Zero instance | Generated purely and deterministically from `AppConfig` + active `ProxyConfig` + verified SHA-256 rule-set artifacts without mutating persisted sources. Saving or dispatching a candidate does not prove application. Distinguish `NotSubmitted`, `InProgress`, `Succeeded`, `Failed`, and `Unknown`. |

Lite and Pro use the same application commands and runtime state. Changing their presentation must not restart the proxy or modify network configuration. Preserve already working settings after a rejected candidate; for an uncertain result, reconcile instead of declaring success or retrying a side effect blindly.

## Configuration, import, and schema ownership

- Validate and normalize subscriptions and imported files at the import boundary before persisting into `ProxyConfig`. Keep persisted `ProxyConfig`, singleton `AppConfig`, and deterministically generated runtime configuration cleanly separated. Imported data must not alter local UI preferences or acquire capabilities.
- Define defaults and precedence at the configuration owner (`AppConfig` vs. `ProxyConfig`). For DNS, `AppConfig.dns` provides the client default and `ProxyConfig.content.runtime.dns` takes precedence when declared on the active configuration. For remote rule sets, downloaded artifacts are read-only and content-addressed by SHA-256 under `<data_dir>/rule-artifacts/`.
- The main application binary persists and reads only the current v2 schema (`znet-sink-v2.db`) without legacy fallback fields or runtime auto-migration branches. Legacy data conversion is handled exclusively by an external migration tool; development and testing must always run against an isolated data directory.

## Application and kernel contracts

- Keep typed request and response shapes, errors, and event semantics at the service boundary. Adapter details do not leak into page components. UI visibility or an advertised capability is not runtime authorization.
- Distinguish dispatch, persisted success, confirmed application, failure, and unknown outcome. Define reconciliation for unknown results and stale or out-of-order events where applicable. Do not silently change an existing field's meaning or success conditions.
- Test at the changed boundary and cover at least the accepted case and the rejected, incompatible, or unknown case. Check affected callers and any shared desktop/mobile contract, without treating that check as mobile platform qualification.

## Changing a boundary

Change the owning API, type or schema before adding a workaround at its call sites. For a new rule, supply a counterexample and put the check at the smallest boundary that can reject it. Do not leave an exception that other callers can copy without an owner and a removal condition.
