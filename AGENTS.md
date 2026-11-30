# AGENTS.md

Load only the standards that match the change. The trigger is what the change affects, not the tool or the initial file list. If the scope expands, load any newly applicable standard before continuing.

| When the task changes | Read before making the change |
| --- | --- |
| Dependency direction, ownership, plugins, or capabilities | [Dependency boundaries](.engineering/architecture.md#dependency-boundaries) |
| Subscription or file import, persisted formats, defaults, config composition, or migration | [Configuration, import, and migration](.engineering/architecture.md#configuration-import-and-migration) |
| Application settings, active configuration references, subscription/static entry ownership, merge-plugin output, or selection retention | [Application configuration](.engineering/application-configuration.md) |
| Configurable desktop pages, widget registration, or plugin UI placement | [Desktop UI composition](.engineering/application-configuration.md#desktop-ui-composition) |
| Frontend-to-host or host-to-kernel requests, responses, events, or error semantics | [Application and kernel contracts](.engineering/architecture.md#application-and-kernel-contracts) |
| TUN, system proxy, OS permissions, start/stop, or recovery after partial failure | [Dependency boundaries](.engineering/architecture.md#dependency-boundaries) and [native verification](.engineering/verification.md#native-network-and-permission-changes) |
| Desktop layout, visuals, copy, or interaction | [Desktop UI design](.engineering/ui-design.md) |
| Desktop primitives, shared composites or domain components, or a page introducing new component behavior or variants | [Desktop UI design](.engineering/ui-design.md) and [component implementation](.engineering/ui-components.md) |
| Release and updater behavior, tags, packaging, signing, or publication gates | [Release and updates](.engineering/release.md) |
| Adding a repository rule or changing its enforcement, review gate, or CI scope | [Engineering enforcement and change control](.engineering/enforcement.md) |
| Runtime behavior, public contracts, tests, CI, or acceptance criteria | [Verification and review](.engineering/verification.md) |

Use the applicable existing checks. Keep tool-specific instructions as pointers to these standards, not copies. A text-only edit that does not affect any of the areas above does not require loading the linked standards.
