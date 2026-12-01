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
| Source material | Subscription, local file or authorized plugin | Treat it as network input. Validate it at the existing boundary. Keep source material separate from local edits. |
| Local network edits | Client-wide or profile-scoped, as defined by the setting | Store changes in the appropriate scope. Do not turn a profile edit into a global override. |
| Effective runtime state | The host and the relevant Zero instance | Saving or dispatching a candidate does not prove application. Only report confirmed effects after authoritative acknowledgment. Distinguish failure from an unknown outcome. |

Lite and Pro use the same application commands and runtime state. Changing their presentation must not restart the proxy or modify network configuration. Preserve already working settings after a rejected candidate; for an uncertain result, reconcile instead of declaring success or retrying a side effect blindly.

## Configuration, import, and migration

- Validate and normalize subscriptions and imported files at the import boundary. Keep original input, local edits, candidate configuration, and effective runtime state distinguishable. Imported data must not alter local UI preferences or acquire capabilities.
- Define defaults and precedence at the configuration owner. For each changed setting, name its scope, what happens when it is missing, and what happens when two sources disagree. Do not reinterpret defaults in the UI or silently widen a profile-scoped change.
- Verify an older persisted example and rejected or partially invalid input. A failed migration must leave the previous readable state intact. Make a migration safe to retry, or make it explicit how to detect that it already completed.

## Application and kernel contracts

- Keep typed request and response shapes, errors, and event semantics at the service boundary. Adapter details do not leak into page components. UI visibility or an advertised capability is not runtime authorization.
- Distinguish dispatch, persisted success, confirmed application, failure, and unknown outcome. Define reconciliation for unknown results and stale or out-of-order events where applicable. Do not silently change an existing field's meaning or success conditions.
- Test at the changed boundary and cover at least the accepted case and the rejected, incompatible, or unknown case. Check affected callers and any shared desktop/mobile contract, without treating that check as mobile platform qualification.

## Changing a boundary

Change the owning API, type or schema before adding a workaround at its call sites. For a new rule, supply a counterexample and put the check at the smallest boundary that can reject it. Do not leave an exception that other callers can copy without an owner and a removal condition.
