# Application configuration

Read the relevant section when changing application settings, desktop page composition, widget registration or placement, or the proxy configuration model used by the desktop client. These rules govern the v0.0.3 refactor. Use the [architecture standard](architecture.md) for general ownership, imports, and migration. Use the [desktop UI design standard](ui-design.md) for visual and interaction requirements.

## Application settings

- Store local application preferences and references separately from proxy profile data and generated runtime configuration. Store the active proxy configuration ID, not a copy of its nodes, groups, rules, source payload, or credentials. Resolve profile data by its ID when needed. The number of nodes must not change this ownership boundary.
- Use lowercase `snake_case` for application-owned serialized configuration keys. Preserve third-party formats at the import boundary and handle legacy fields through migration. This rule does not prescribe JSON, YAML, or a storage engine.
- Keep interface preferences local. A subscription, imported proxy file, or plugin-managed proxy payload must not set the UI mode, navigation, widget placement, or tool visibility. Changing UI preferences must not modify the proxy configuration or reconnect.

## Desktop UI composition

- Select the built-in layout by mode. Persist user adjustments in `ui.pages`, not a copy of the built-in layout. Do not introduce a separate `layout_id` for the mode's default layout.
- Only Overview and Debug Components accept configurable widget placement. Keep other feature-page layouts fixed. A `page_id` in configuration does not make the page editable or open it to arbitrary plugin placement.
- Separate widget registration from placement. A `page_id` identifies an existing page and a `widget_id` identifies one registered widget type. The same widget implementation may be reused on different allowed pages. Configuration may reference registered widgets; it does not define, load, or execute arbitrary UI code. Ordinary shared components such as buttons, forms, and dialogs do not need widget IDs.
- Enforce plugin placement at the host boundary. A plugin may register a widget through the supported host interface and request placement at an explicitly exposed position. Registration alone does not mount a widget, grant permissions, or allow a plugin to replace a page layout. A fixed page may expose an explicit extension position in the future without becoming user-rearrangeable.

## Proxy configuration and selection

- Manage subscriptions and static configurations in one list as independent entries. A subscription is a refreshable proxy configuration; a static configuration does not require a subscription. Updating one entry retains its ID. Do not create separate user-managed subscription and generated-profile entries for the same source.
- At runtime, resolve only the selected proxy configuration. The host generates runtime input from that configuration, the applicable local settings, and permitted local selections. Do not merge configurations as part of activation or write generated runtime input back into a source. Importing data must not enable OS capture.
- Keep multi-configuration merging out of the base application's activation path. A merge plugin uses only the inputs explicitly selected by the user and creates a separate local managed static configuration. Keep the inputs unchanged and validate the result as an independent configuration. Do not automatically activate the result.
- For `select`, remember the member tag within the configuration and group. A matching tag remains selected after refresh, even if the member's parameters changed. Do not derive an endpoint fingerprint. If the tag is absent, use the first valid member in group order, whether a node or a subgroup; a subgroup follows its own strategy. Report an unusable group if there is no valid member. Do not guess among ambiguous tags, silently switch to direct, or rewrite the user's saved choice as a side effect of fallback.
- For `urltest`, let the kernel own automatic selection. Keep the current usable member when its measured latency is within the group's tolerance of the fastest usable member. Otherwise let the group reselect when the member is unavailable or comparable measurements show it is outside tolerance. Do not use stale measurements to force a change or persist an automatic result as a manual pin. These rules govern selection after a source update is applied; they do not define when updates are applied.
