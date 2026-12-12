# Verification and review

For how to introduce or change an enforcement rule, see [engineering enforcement](enforcement.md).

## Android optimization acceptance

For Android integration, prove that the shipped client reaches the new implementation through its real entry point. Source presence, compilation, and mock calls alone do not establish this. Identify the previously optimized APK and candidate by hash. Record build variant, ABI, toolchain, compression, and source fingerprints; compare on the same device and local fixtures. Exercise new protocols with traffic confirmed on the intended outbound.

Report comparable cold start, steady CPU, peak memory, import latency, network success rate, throughput and tail latency, plus APK bytes and installed footprint separately. Keep prior safety and stability gates. Require a repeatable improvement in the claimed dimension without a reproducible regression in the protected dimensions; a smaller APK does not excuse slower networking or removed functionality. Missing samples, excessive variance, or emulator-only evidence for a physical-device gate mean **unverified**, not passed.

## Choose evidence that matches the change

| Change | Evidence |
| --- | --- |
| Bug fix | Add a regression at the owner boundary; show that it distinguishes the broken behavior from the expected behavior. |
| Configuration or service contract | Test accepted input and a rejected or conflicting input. Verify what was saved and what actually took effect separately. |
| Desktop interaction | Exercise the real user entry point; cover the normal path and relevant failure or recovery. Attach a screenshot or recording for visual changes, but do not use it as proof of OS effects. |
| Native network or platform behavior | Verify on the affected platform in an isolated environment. Report which combinations were exercised; browser fixtures and package builds are not installed network tests. |
| CI, fixtures or acceptance rules | Explain the rule change and preserve a counterexample that the changed check still catches. Require human review before merging changes to the gate. |

## Reuse the existing checks

- Use the narrowest existing regression first. For cross-layer work, run `pnpm verify` when the environment supports it. For browser interaction, also use `pnpm test:ui-browser`; it is not part of `pnpm verify`.
- For Rust proxy-configuration, subscription, rule-artifact, or runtime-composition changes, run `cargo test --manifest-path src-tauri/Cargo.toml --workspace --locked` (or targeted suites such as `--test domain_tests` and `--lib proxy_config`). Always verify persistence against an isolated temporary directory or `ZNET_SINK_DATA_DIR`, never production user data. Do not treat frontend tests as a substitute for the Rust suite.
- For shared contracts, keep the existing desktop and mobile regression checks. Mobile build, device or VPN qualification is a separate claim.
- Reserve host installation and privileged network checks for the intended platform. Do not run them against a live user setup by default.

## Native network and permission changes

- Name the OS service or resource affected, the side-effect owner, any permission required, and who restores the prior state. Check both refused and granted permissions where relevant.
- In an isolated environment on each affected platform, exercise normal activation and cleanup, and at least one failure after a partial side effect. Verify the app does not report success prematurely and restores resources it owns without overwriting unrelated state. For startup or exit changes, also check restart after interruption.
- Use focused existing suites where they match the change, such as `pnpm test:tun-recovery` and `pnpm test:runtime-lifecycle`. Mocks, UI fixtures, and package builds are not proof of OS behavior. Report platforms and failure cases not exercised.

## Review and delivery

The PR must state the behavioral change, where the constraint is enforced, the checks that passed or failed, and any checks not run. Report simulator, mock, real-kernel and installed-device evidence separately. A green build alone does not establish that the feature works.

Do not skip checks, relax assertions, broaden retries or suppress errors just to pass CI. If a contract genuinely changes, change the owner and its tests together, and explain the effect on callers and persisted data.
