# Engineering enforcement and change control

Read this when introducing a project rule or changing an ownership boundary, verification gate, or delivery policy. Use the domain standards for the actual contracts. This document defines how to make and enforce them.

## Put each rule at the right boundary

1. Make the supported path the easiest path through the owning type, service, or shared component. Keep a working example in the codebase when introducing a new pattern. Do not make every caller reproduce ownership or permission checks.
2. If an invalid pattern can be identified deterministically, reject it at the smallest reliable boundary. Prefer existing compiler, lint, or test tooling. Include a negative case that fails without the protection and a message that identifies the supported alternative. Do not block known legacy violations globally during an unrelated change.
3. For behavior that must be observed, document a reproducible scenario with the user entry point, fixture, expected result, and forbidden side effect. Keep the scenario by its test or link it from the affected standard. A screenshot proves appearance, not persisted state or a native effect. See [verification](verification.md).
4. Use written guidance for decisions that require judgment. A temporary exception must be scoped and name its owner, reason, and removal condition. Do not weaken the gate to land an unrelated change.

Keep `AGENTS.md` as a task router. Tool-specific files or skills can point to the same standards and existing commands; they are not parallel sources of rules. A recurring review correction should improve the owning API, example, or check where possible rather than lengthening every agent's prompt.

## Ownership and enforcement coverage

Existing coverage below refers to the named checks and their tested cases only. A missing or partial check does not make a standard optional. Proposed verification is not an existing gate.

| Boundary and owner | Existing mechanism | Enforcement goal |
| --- | --- | --- |
| [Local application settings and page composition](application-configuration.md); settings owner and desktop composition owner | `pnpm test:product-composition`, `pnpm test:cross-mode-state` cover existing composition and cross-mode cases. | Prove that valid imported proxy data cannot write local appearance or layout; local layout persists without touching network lifecycle. Reject widget edits outside approved pages. |
| [Proxy entry identity and selection](application-configuration.md#proxy-configuration-and-selection); host configuration services and kernel policy | `pnpm test:config-workspace`, `pnpm test:subscriptions`, and Rust subscription regressions cover existing catalog and refresh behavior. | Exercise manual selection retention, temporary fallback, and restoration through refresh and application. Keep download, persistence, and confirmed runtime effect distinct. Do not define refresh-application timing in a verification rule. |
| [Desktop design](ui-design.md) and [component implementation](ui-components.md); shared UI and composition owners | `pnpm test:ui-controls` already rejects selected raw controls in feature code; `pnpm test:ui-browser` exercises existing interactions. | Make shared editors and layouts the default. Verify validation focus, accessible errors, visible actions, and draft retention; review light/dark appearance and desktop readability separately. |
| [Host and kernel contracts](architecture.md#application-and-kernel-contracts); host service owners and kernel adapters | `pnpm test:runtime-lifecycle` and `pnpm test:tun-recovery` provide focused regressions, not installed OS qualification. | Constrain calls through service boundaries and cover denied permissions, partial failure, uncertain outcomes, and cleanup on affected systems in isolation. |
| [Plugin capabilities](architecture.md#dependency-boundaries); host capability and placement owners | `pnpm test:ui-controls` includes existing plugin permission checks. | Reject unauthorized operations and unsupported placement at the host boundary. Registration alone must neither grant permission nor mount UI. |
| [Persistence](architecture.md#configuration-import-and-migration) and [release](release.md); persistence and release owners | Existing config validation, release version, updater, and stable readiness checks cover their named contracts. | Preserve readable data through atomic persistence within the current schema; breaking schema changes are isolated and handled outside the main binary. Keep installed-platform evidence distinct from mocks and builds. Make release and compatibility exceptions explicit. |

## Review and CI

- Within an existing boundary, use the supported path and report the relevant evidence. For persisted schema, cross-layer contracts, native effects, or plugin capabilities, document the user-visible effect, compatibility impact, verification, and recovery before approval.
- Changes that relax enforcement, expand privileges, change release eligibility, or authorize publication require maintainer approval. A PR must not disable its own check to get a green result.
- Select checks by affected behavior. Content-only docs should not need application builds; documentation that changes an executable example, verification contract, or release input is not content-only. Keep required checks reportable before changing workflow routing. CI takes the lightweight path only for a complete diff limited to regular Markdown files in the documentation and guidance allowlist. Release notes consumed by packaging, non-Markdown files, mixed changes, and uncertain ranges use normal CI. The lightweight path checks whitespace and added relative file links; it does not build the app or check external URLs.
- Adopt new checks for changed paths or explicitly bounded cases when legacy violations exist. Track exceptions; do not imply the rest of the tree is already compliant.
- Evaluate whether repeat review defects disappear and whether another contributor can reproduce the result. Establish comparable startup, idle resource, and key-page baselines before adopting numerical performance gates.
