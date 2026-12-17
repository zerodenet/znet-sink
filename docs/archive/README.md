# Archived experiment references

This directory is archival only. Nothing here is imported, built, wired into the
product, or included in a release.

## Android provider-shape diagnostic experiment

- Baseline: `47735651ea36dde097d791b6bd337e362ef3cf2a`
- Diff: `provider-shape.patch` (pure-text unified diff with minimal context;
  six modified files and one added file).
- Scope: test-only Cargo feature `provider-shape-test` with an Android-only,
  non-test compile guard. It records 17 fixed decimal counters for provider URI
  rejection shapes and emits them through one fixed Android diagnostic tag. It
  adds no per-line state, global state, storage, retry, or extra network request.
- Status: unmerged experiment. This archive does not build or test it and makes
  no product behavior change.
- Unresolved: full Cargo integration, Android build, and device attribution were
  not verified. The experiment's host-only checks are not device or release
  acceptance. Any future build or device use requires separate review and
  explicit authorization.
- Files: `Cargo.toml`, `proxy_config.rs`, `subscription_parser.rs`,
  `subscription_parser/inventory.rs`, `subscription_parser/providers.rs`,
  `subscription_parser/uri_list.rs`, and new `subscription_parser/shape.rs`
  under `src-tauri/`.
- Privacy: the diff contains no real sources, group or node names, network
  addresses, device information, account names, local paths, credentials,
  runtime output files, screenshots, packages, or measurement artifacts.

## Performance experiment conclusions

Raw performance patches and measurement artifacts are not archived because they
are unmerged, environment-specific, or superseded. Only sanitized conclusions
with clear evidence are kept:

- Import parsing (host-only microbenchmark with synthetic inputs): the candidate
  combining inline-tree reuse and leaf-scoped JSON emission reduced hot median
  parsing time by about 20% for a 1000-node input. This is not an application
  package, device, or real-source speedup claim. One existing validation test
  still failed, and the candidate was not merged.
- Large URI startup (host-only release measurement with synthetic inputs):
  864-node and 1000-node lists completed startup within the 10-second budget on
  the release host; an earlier non-release host timeout was not reproduced. No
  product fix was implemented or merged, and device behavior remains unverified.
