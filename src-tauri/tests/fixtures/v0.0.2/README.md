# v0.0.2 desktop upgrade fixture

Source: published prerelease [v0.0.2-rc.202611170914](https://github.com/zerodenet/znet-sink/releases/tag/v0.0.2-rc.202611170914), commit `f202bd2c55241aa7d5677696650df9fbb820040a`. If the final v0.0.2 release uses a different persistence contract, add its own fixture; keep this already-published RC case.

The fixtures were written and reopened by the exact RC's Rust settings and SQLite services on isolated Linux, with synthetic `.example.test` data only. This did not launch the app, the kernel, a subscription fetch, or any OS networking. The generator uses the RC's subscription parser to make source material and its persistence API to save the test records. It requires a new output directory and checkpoints its isolated database before exit. These are not manually constructed SQL records and are not captured user data.

| Fixture | SHA-256 |
| --- | --- |
| `app-config.json` | `e87c0c23c4fe53c52570f2bab06e6794a6ee2c0cb95e2afa6e86408ce09ef1d1` |
| `znet-sink.db` | `bdb02ce68ee413c6cd4ffd9469beb484779f1a9394f5982efaf2a9fa109218ca` |

## Re-run the upgrade regression

From the repository root:

```sh
cargo test --manifest-path src-tauri/Cargo.toml --locked -p gui --test domain_tests v002_upgrade
```

The current host opens a fresh copy of the old database and settings, checks the schema advanced, and verifies the active profile, linked subscription, independent static configuration, saved selector, and explicit non-default preferences. It then saves an unrelated theme change and reopens both stores. Keep the original fixture immutable. Run this regression for settings serialization, SQLite schema, configuration identity, or startup-default changes. Extend it when a new migration is introduced.

## Regenerate from the same RC

In a separate checkout at the pinned commit, with the normal Tauri build prerequisites installed, copy `generate.rs` to `src-tauri/examples/generate_v002_fixture.rs`. Run:

```sh
cargo run --manifest-path src-tauri/Cargo.toml --locked -p gui \
  --example generate_v002_fixture -- /absolute/path/to/new-fixture-directory
```

After successful exit, retain the closed `app-config.json` and `znet-sink.db` only. Do not substitute a rolling backup or copy a live database's main file without a consistent snapshot.

This baseline is a host storage regression, not installed-package acceptance. The eventual v0.0.3 release still needs package-to-package upgrades on supported platforms, interrupted migration and recovery checks, a real subscription refresh, and verification that upgrades do not alter startup behavior or replay first-use onboarding.
