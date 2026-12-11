# Activate the unified Core pin (maintainers only)

`scripts/core-pin.json` is deliberately empty of pin values until the **official Core maintainer and client release owner** approve the same source. The host workflows fail before Core checkout or Cargo while it is pending. There is no dispatch input, branch fallback, or exemption for packaging. Do not use the historical R6 overlay, a stash, the current GUI revision, or a CI branch as authority.

Choose one source path before filling the receipt:

- **Promote reviewed R6 content.** Reconstruct the tracked tree `b0875f680ad00b797056bf85d263aa9efcd6ee68` plus the untracked-source tree `42fb37b73e909d618b7682f901445071ce71185d` in isolation. Review the file inventory and retirement changes, then submit the selected source to the official Core repository as an ordinary reviewed commit. Neither historical object is the release pin.
- **Port to an official supported revision.** The Core owner names a full upstream candidate SHA. Diff it against the reconstruction above, port or account for the R5/R6 changes and retirement API, and qualify the resulting commit. A successful compile, the current GUI revision, or a moving branch does not establish equivalence.

1. The Core maintainer selects a **full 40-hex commit** in `zerodenet/core` and authorizes an **official immutable release tag** resolving to it. The release owner records both approvals and an independent content-equivalence/diff receipt against the recovered R6 overlay. Resolve or explicitly accept any differences before activating the pin. This verifier checks the binding; it cannot decide who authorized it or publish a tag.
2. In a clean isolated checkout from the official repository, fetch the release tag and detach to the approved commit. Use the following to read the binding and compute the source digest (Python 3.11+ is required by the verifier). Use a fresh checkout without local archive attribute overrides. The digest is SHA-256 of the **uncompressed Git commit archive** with a fixed tar umask, not a working-directory tarball or an APK digest. Compare it independently before recording it.

   ```bash
   set -euo pipefail
   : "${CORE_TAG:?set to the approved release tag name, without refs/tags/}"
   : "${CORE_COMMIT:?set to the approved full commit SHA}"
   test "$(git -C ../core rev-parse --verify "refs/tags/${CORE_TAG}^{commit}")" = "$CORE_COMMIT"
   test "$(git -C ../core rev-parse --verify HEAD)" = "$CORE_COMMIT"
   git --no-replace-objects -C ../core -c tar.umask=0000 archive --format=tar "$CORE_COMMIT" | shasum -a 256
   ```

3. Put the approved SHA, tag name, and digest in `scripts/core-pin.json` as `commit`, `tag`, and `source_sha256`. Set the three GUI `rev` values (`zero-api`, `zero-config`, `zero-rule`) in `src-tauri/Cargo.toml` to that SHA and regenerate `src-tauri/Cargo.lock` with Cargo, reviewing all dependency changes. Every GUI package sourced from Core must resolve to that same SHA. Keep the four embedded crates and five vendor patches in `src-tauri/crates/mobile-runtime/Cargo.toml` bound to their canonical paths in `../core`; regenerate its lock with Cargo if Core changed the graph. Do not land any local `core-N` manifest substitutions. Review and land the receipt, manifest and lock changes together. Keep build outputs outside `../core`: tracked edits, staged changes, untracked files (including ignored files), sparse/hidden index entries, and escaping paths block verification.
4. Run `python3 scripts/test-core-pin.py -v` and `python3 scripts/verify-core-pin.py` from the client checkout. The first command uses synthetic local Git fixtures; the second must pass for the approved production inputs. Run the manual `mobile-host` Android Rust check to get `cargo metadata --locked` and `cargo check --locked` for both manifests at `aarch64-linux-android`. Independently verify GUI validation ↔ runtime parsing for positive and negative DNS/CAS/Mieru inputs. Record the exact client/Core pair and checksums for every input, retain failures, and do not relax deadlines or retry away red runs.
5. Build proof only when separately authorized by the R7 release gates. Use a clean sibling checkout at the pinned SHA, configure `ANDROID_HOME` (or `ANDROID_SDK_ROOT`), the pinned NDK and JDK, and run `bash scripts/build-android-debug.sh` from the client. Do not inject a prebuilt runtime into a same-source package. An approved pin or green fixture is not authorization to build, sign for distribution, publish, or run device/Battle checks.
