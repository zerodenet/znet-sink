# Desktop UI component implementation

Read this when adding or changing a desktop primitive, shared composite, domain component, or a component behavior or variant introduced by a page. For ordinary placement of existing components, use the [UI design standard](ui-design.md). This document defines how to implement it, not a second design system.

## Choose the right layer

| Need | Where it belongs |
| --- | --- |
| New size, intent, or behavior on an existing control | Add a named variant to the existing shared primitive if it serves a documented use case. Do not recreate the control. |
| Repeated structure or interaction | Compose primitives into a shared composite, such as a filter bar, form field group, or editor action bar. Keep it independent of domain data sources. |
| Product-specific state and actions | Use a domain component that composes shared UI and uses typed app service contracts, such as a subscription editor or connection control. |
| Feature-only arrangement | Compose at feature level using existing slots and components. Do not promote a one-off arrangement or introduce a page-specific visual language. |

## Build on shadcn

- Start from the checked-in project primitives. The current shadcn-svelte registry and aliases are in [`components.json`](../components.json); `$lib/components/ui` is the primitive entry point. Import from the component entry point rather than internal implementation files. If a primitive is missing, add it in the shared layer using the configured registry and review the generated diff and dependency changes.
- Put semantic tokens and shared variants in their owners. Page-level classes may position the component; they must not override its internal colors, control height, focus treatment, or error styling. Do not fork primitive markup to fix a single screen.
- Do not replace shared controls with native tags or a second headless implementation in feature code when an equivalent primitive exists. Keep native semantics for controls in the primitive layer. Any exception must describe the missing behavior and use a scoped, reusable implementation, not a blanket exemption from checks.
- Compose dialogs, menus, listboxes, tooltips, and tabs with their shared primitives. Preserve their labeling, keyboard navigation, focus trap and restoration, and overlay layering. In nested overlays, Escape and Tab must go to the inner overlay first. Do not attach an extra global keyboard handler to work around one page.

## Define the public behavior

- Use typed inputs, documented defaults, and named callbacks or events. Make the owner of editable state explicit. A composite receives data and emits user intent; it does not call Tauri, poll a service, or mutate a global store. Domain components use typed app services, preserve drafts on failure, and report confirmed rather than assumed success.
- Keep style variants (such as size or intent) separate from actual state (such as loading, invalid, selected, read-only, or disabled). Map only relevant states. Prefer small named variants and slots to a collection of interacting flags. Descriptions are optional; omit the description region when no information is needed.
- Use a single form contract: labels and errors associate with their fields, failed validation opens the necessary group and moves focus, and a shared bottom action bar keeps submit and cancel visible. A page must not reimplement these behaviors for its own editor.

## Review a component change

- Provide examples for the default and changed variants and relevant states. Check both themes, long content and narrow width, keyboard operation, and accessible names. For an editor, show the invalid field and error above the action bar after keyboard submission, then check that a rejected save preserves input.
- Use the existing `pnpm test:ui-controls` guard for common control contracts and `pnpm test:ui-browser` for interaction regressions. Static checks do not prove focus, layout, or readability. Reuse the existing browser harness; capture screenshots for visual review where needed.
