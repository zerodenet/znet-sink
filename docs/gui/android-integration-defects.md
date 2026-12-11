# Android integration defect ledger

Scope: isolated source integration only. No APK install, device operation, target-branch fast-forward, release, or performance Battle.

- Feature baseline: b6241d70041c042472214019823c16f96474e6b9
- First upstream parent: 5304add1e9cb7072d22d0f7482fee72274eb4790
- Required descendant: ccb5e7c5cb8f989acaa47f52027a97f0abc19a71
- Candidate SHA: **not frozen**. Working-tree evidence is not approval. The review packet records the immutable SHA and parents after both merges.

Source reports: archived Round 6 judge-r6-mumu-review.md and Round 7 r7-forensic-diagnosis-gpt.md. Attach DeepSeek findings by ID when received. Local logs named below are under this worktree's ignored src-tauri/target directory.

| ID | Reproduce / expected | Change and evidence | State |
| --- | --- | --- | --- |
| R6-01 DNS save admits bad values; recovery | Kiro §2.1: three vpnStartProxy calls reached the host and hit a persisted bad DNS definition, not a silent click or a Fenced owner. A bad CAS must not overwrite a valid config; an already-bad row must be repairable without clearing data. | V2 DNS shape/semantic validation and target-only offline switch. merge-f1-v2-live2.log: 8 actual Rust service regressions passed, including reject/reopen/repair. Need editor-entry and packaged native contract confirmation. | Owner tests passed; open |
| R6-02 Switch drops physical TUN | Kiro §2.2: 15 trials already had TUN off after switch. A confirmed active switch must preserve capture and attachment or report unknown. | Native V2 receipt checks profile/instance/revision/capture; persistence follows confirmation. Negative receipt tests are not live capture proof. | Open; linked JNI/native evidence required |
| R6-03 Rule mode TypeError | Kiro §3.3: select Rule with incomplete mode capabilities, expect no throw/no spurious write. | Guard missing capability list in shared command owner. Add real MobileAppShell negative test. | Open pending regression |
| R6-04 VPN permission stale on resume | Kiro §3.4: refuse consent, grant outside app, resume without relaunch; show authoritative status without enabling capture. | Verify foreground status read against native snapshot and test first foreground when owner is idle. Browser mock is not installed OS proof. | Open |
| R6-05 Dark Rules text clips | Kiro §3.5: two dark Mobile Rules labels clip. Check narrow/mobile and desktop separately. | The ccb5e7c5 rule clipping change is desktop-specific; it does not close the Mobile Rules finding. Verify both actual entries. | Open |
| R6-06 API validation lacks field | Kiro §3.6: invalid api.control must name the field without exposing source/credentials. | Fixed path and guidance for control-specific validator errors, generic API reason otherwise. | Open pending regression |
| R6-07 Missing evidence channel | Kiro §3.7: N0–N5/S1 could not be read. Production IPC restrictions are not a defect. | Keep production capability restrictions. An authorized device gate needs a debug-only, read-only fixed allowlist and bounded trace, then evidence of intended egress. | Blocked on frozen core/device authorization; Battle paused |
| R6-08 Fenced retirement | Kiro §2.2 and forensic §1: unconfirmed embedded-runtime stop permanently fences replacement. Do not overlap native owners or pretend retirement. | V2 apply non-replay is not an embedded-owner retirement fix. Need same-owner stop/cleanup proof in native runtime harness, then authorized lifecycle evidence. | Open |
| R6-09 Package budget / source provenance | Kiro §1: B3 45.81 MiB and A-s4 43.72 MiB exceed 41.5 MiB debug ceiling. Historical dirty core cannot be inferred. | Historical artifact hashes in [parity record](android-upstream-parity.md); no candidate package or installed-size claim. The isolated mobile-runtime manifest lacks required sibling core sources. Need authorized frozen inputs and an isolated non-device build. | Blocked on linked-core provenance |
| R7-02 Probe attribution and peak | Forensic §2: click timestamp is not completion; compare same 1,024 results including black holes. | Previous-phase scalar deadline owner/equivalence evidence is not native peak/baseline evidence. No new performance replay in this phase. | Functional evidence only; peak gate open |
| R7-03 Import/activation split | Forensic §3: timing included pre-submit work/broad DOM search. Test new/current, connected inactive, rejection/retry, overlap. | merge-v2-f3-resume.log: 7 actual MobileAppShell / mocked v2 transport tests passed. Device timing and exact capture handoff remain separate gates. | Shell tests passed; native gate open |
| R7-07 Background CPU, N3/N5, flags, N8 | Forensic §§4–5 and Kiro §1: partial samples, unsampled paths and MuMu-only evidence do not qualify device gates. | Don't inject unverified fallback equivalence or degrade link semantics. Evidence plan and protected metrics in parity record; Battle paused. | Open |

Release gate: freeze SHA and parents; DeepSeek 6535e610 reruns that SHA. Send both reports, raw evidence, and reproduced disagreements to Kiro b26ba157 only when complete. Any code edit restarts review for a new SHA. No fast-forward or Battle without closed verdict items and Kiro GO for that exact SHA.
